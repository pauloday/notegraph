//! The editing commands of the `notegraph` command line: what a script
//! (an LLM agent's reply, say; see `docs/AGENT_NOTES.md`) uses to add
//! notes, links, tags, log and file notes and groups to a canvas file
//! without touching its JSON or knowing where anything sits on the map.
//!
//! Every command reads the file, makes its change and writes the file
//! back atomically; anything it does not touch stays as it was. A note
//! is named by its id or its title (titles are unique), a paragraph by
//! its number from 0 after the title, as the file counts them, and a
//! range of a file note's lines as editors number them (`40-55`).
//!
//! Notes go in a free cell (near another note if asked) when the file's
//! notes are arranged by hand, and are left to the automatic layout when
//! they are not. `group add` lays its notes out by their links as if
//! nothing else were on the map, then moves them into the nearest blank
//! space big enough for them.
//!
//! [`run`] takes the arguments after `notegraph` and does the work; the
//! frontend only supplies standard input and prints what it returns.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use crate::document::{Document, Lines, LinkId};
use crate::grid::{self, Cell, Group, GroupKind};
use crate::id::NodeId;
use crate::jsoncanvas::Canvas;
use crate::log::{self, Log};
use crate::page::Page;

/// The commands, for the usage text.
pub const USAGE: &str =
    "       notegraph note add FILE --title TITLE [--para TEXT]... [--stdin] [--id ID]
                          [--color C] [--near NOTE] [--open]
       notegraph note append FILE NOTE [--para TEXT]... [--stdin]
       notegraph note color FILE NOTE COLOR
       notegraph link FILE --from NOTE [--from-para N | --from-lines A-B]
                      --to NOTE [--to-para N | --to-lines A-B] [--label LABEL] [--color C]
       notegraph tag FILE TAG NOTE...
       notegraph log add FILE --title TITLE --input PATH [--defaults TEXT | --defaults-stdin]
                         [--executable] [--id ID] [--near NOTE]
       notegraph file add FILE --title TITLE --input PATH [--id ID] [--near NOTE]
       notegraph group add FILE --label LABEL [--color C] [--kind row|column|stack]
                           [--near NOTE] NOTE...";

/// Whether `command` (the first argument) is one of these commands.
pub fn is_command(command: &str) -> bool {
    matches!(command, "note" | "link" | "tag" | "log" | "file" | "group")
}

/// Runs the command in `args` (everything after `notegraph`), reading
/// standard input with `stdin` if the command asks for it. Returns what
/// to print: a new note's or group's id, or nothing.
pub fn run(args: &[String], stdin: &mut dyn FnMut() -> String) -> Result<String, String> {
    let (command, rest) = match args {
        [first, second, rest @ ..]
            if matches!(first.as_str(), "note" | "log" | "file" | "group") =>
        {
            (format!("{first} {second}"), rest)
        }
        [first, rest @ ..] => (first.clone(), rest),
        [] => return Err("no command".into()),
    };
    let args = Args::parse(rest)?;
    let path = PathBuf::from(args.positional.first().ok_or("no FILE given")?);
    let json = std::fs::read_to_string(&path)
        .map_err(|err| format!("cannot open {}: {err}", path.display()))?;
    let mut canvas =
        Canvas::from_json(&json).map_err(|err| format!("cannot open {}: {err}", path.display()))?;
    let notes = &args.positional[1..];
    let out = match command.as_str() {
        "note add" => {
            no_extra(notes)?;
            let paragraphs = args.paragraphs(stdin);
            let near = args.near(&canvas)?;
            let id = add_note(
                &mut canvas,
                args.required("title")?,
                paragraphs,
                args.value("id"),
                near,
            )?;
            args.style(&mut canvas, &id)?;
            id.as_str().to_owned()
        }
        "note append" => {
            let [note] = notes else {
                return Err("note append takes FILE and one NOTE".into());
            };
            let id = find(&canvas.document, note)?;
            let paragraphs = args.paragraphs(stdin);
            let page = canvas.document.page_mut(&id).expect("found");
            if page.log().is_some() {
                return Err(format!(
                    "“{note}” is a log or file note: its text is a file's"
                ));
            }
            page.append_paragraphs(paragraphs);
            String::new()
        }
        "note color" => {
            let [note, color] = notes else {
                return Err("note color takes FILE, NOTE and COLOR".into());
            };
            let id = find(&canvas.document, note)?;
            let color = parse_color(color)?;
            canvas
                .document
                .page_mut(&id)
                .expect("found")
                .set_color(color);
            String::new()
        }
        "link" => {
            no_extra(notes)?;
            let from = find(&canvas.document, args.required("from")?)?;
            let to = find(&canvas.document, args.required("to")?)?;
            let from_para = args.number("from-para")?;
            let to_para = args.number("to-para")?;
            let from_lines = args.lines("from-lines", from_para)?;
            let to_lines = args.lines("to-lines", to_para)?;
            let color = args.value("color").map(parse_color).transpose()?.flatten();
            let id = link(
                &mut canvas.document,
                (&from, from_para),
                (&to, to_para),
                args.value("label").unwrap_or(""),
                color,
            )?;
            for (page, lines) in [(&from, from_lines), (&to, to_lines)] {
                if let Some(lines) = lines {
                    set_lines(&mut canvas.document, id, page, lines)?;
                }
            }
            String::new()
        }
        "tag" => {
            let [tag, notes @ ..] = notes else {
                return Err("tag takes FILE, TAG and at least one NOTE".into());
            };
            if notes.is_empty() {
                return Err("tag takes FILE, TAG and at least one NOTE".into());
            }
            let ids = notes
                .iter()
                .map(|n| find(&canvas.document, n))
                .collect::<Result<Vec<_>, _>>()?;
            tag_notes(&mut canvas, tag, &ids)?;
            String::new()
        }
        "log add" | "file add" => {
            no_extra(notes)?;
            let input = args.required("input")?.to_owned();
            let title = args.required("title")?.to_owned();
            let near = args.near(&canvas)?;
            let id = if command == "log add" {
                let defaults = match (args.value("defaults"), args.flag("defaults-stdin")) {
                    (Some(_), true) => {
                        return Err("give --defaults or --defaults-stdin, not both".into())
                    }
                    (Some(text), false) => text.to_owned(),
                    (None, true) => stdin().trim_end_matches('\n').to_owned(),
                    (None, false) => String::new(),
                };
                add_log(
                    &mut canvas,
                    &path,
                    &title,
                    &input,
                    defaults,
                    args.flag("executable"),
                    args.value("id"),
                    near,
                )?
            } else {
                add_file(&mut canvas, &title, &input, args.value("id"), near)?
            };
            id.as_str().to_owned()
        }
        "group add" => {
            let ids = notes
                .iter()
                .map(|n| find(&canvas.document, n))
                .collect::<Result<Vec<_>, _>>()?;
            let kind = match args.value("kind") {
                None => GroupKind::Freeform,
                Some(k @ ("row" | "column" | "stack" | "freeform")) => GroupKind::from_name(k),
                Some(other) => return Err(format!("unknown group kind “{other}”")),
            };
            let color = args.value("color").map(parse_color).transpose()?.flatten();
            let near = args
                .value("near")
                .map(|n| find(&canvas.document, n))
                .transpose()?;
            let id = add_group(
                &mut canvas.document,
                &ids,
                args.required("label")?,
                color,
                kind,
                near.as_ref(),
            )?;
            id.as_str().to_owned()
        }
        other => return Err(format!("unknown command “{other}”")),
    };
    canvas
        .save(&path)
        .map_err(|err| format!("cannot save {}: {err}", path.display()))?;
    Ok(out)
}

/// The options and positional arguments of a command.
struct Args {
    positional: Vec<String>,
    /// Each option's values, in order (`--para` repeats).
    values: BTreeMap<String, Vec<String>>,
    flags: HashSet<String>,
}

/// Options that take no value.
const FLAGS: [&str; 4] = ["stdin", "open", "executable", "defaults-stdin"];

impl Args {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut parsed = Self {
            positional: Vec::new(),
            values: BTreeMap::new(),
            flags: HashSet::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.strip_prefix("--") {
                Some(name) if FLAGS.contains(&name) => {
                    parsed.flags.insert(name.to_owned());
                }
                Some(name) => {
                    let value = args
                        .next()
                        .ok_or_else(|| format!("--{name} needs a value"))?;
                    parsed
                        .values
                        .entry(name.to_owned())
                        .or_default()
                        .push(value.clone());
                }
                None => parsed.positional.push(arg.clone()),
            }
        }
        Ok(parsed)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.values
            .get(name)
            .and_then(|v| v.last())
            .map(String::as_str)
    }

    fn required(&self, name: &str) -> Result<&str, String> {
        self.value(name)
            .ok_or_else(|| format!("--{name} is needed"))
    }

    fn flag(&self, name: &str) -> bool {
        self.flags.contains(name)
    }

    /// The line range of option `name` (`40-55`), refused beside a
    /// paragraph number `para` for the same end.
    fn lines(&self, name: &str, para: Option<usize>) -> Result<Option<Lines>, String> {
        let Some(value) = self.value(name) else {
            return Ok(None);
        };
        if para.is_some() {
            let end = name.trim_end_matches("-lines");
            return Err(format!("--{name} and --{end}-para can't both be given"));
        }
        Lines::parse(value)
            .map(Some)
            .ok_or_else(|| format!("--{name} takes lines from 1 like 40-55, not “{value}”"))
    }

    fn number(&self, name: &str) -> Result<Option<usize>, String> {
        self.value(name)
            .map(|v| {
                v.parse()
                    .map_err(|_| format!("--{name} takes a paragraph number, not “{v}”"))
            })
            .transpose()
    }

    /// The paragraphs of `--para`, then of standard input, one a line,
    /// with `--stdin`.
    fn paragraphs(&self, stdin: &mut dyn FnMut() -> String) -> Vec<String> {
        let mut paragraphs: Vec<String> = self.values.get("para").cloned().unwrap_or_default();
        if self.flag("stdin") {
            let text = stdin();
            paragraphs.extend(text.trim_end_matches('\n').split('\n').map(str::to_owned));
        }
        paragraphs
    }

    /// The note `--near` names, if any.
    fn near(&self, canvas: &Canvas) -> Result<Option<NodeId>, String> {
        self.value("near")
            .map(|n| find(&canvas.document, n))
            .transpose()
    }

    /// Applies `--color` and `--open` to new note `id`.
    fn style(&self, canvas: &mut Canvas, id: &NodeId) -> Result<(), String> {
        if let Some(color) = self.value("color") {
            let color = parse_color(color)?;
            if let Some(page) = canvas.document.page_mut(id) {
                page.set_color(color);
            }
        }
        if self.flag("open") {
            canvas.open.retain(|o| o != id);
            canvas.open.insert(0, id.clone());
        }
        Ok(())
    }
}

/// Fails if a command that takes only FILE was given more.
fn no_extra(extra: &[String]) -> Result<(), String> {
    match extra.first() {
        Some(arg) => Err(format!("unexpected argument “{arg}”")),
        None => Ok(()),
    }
}

/// The note `name` names: its id, else its title.
pub fn find(document: &Document, name: &str) -> Result<NodeId, String> {
    let id = NodeId::from(name);
    if document.page(&id).is_some() {
        return Ok(id);
    }
    document
        .page_titled(name, &NodeId::from(""))
        .cloned()
        .ok_or_else(|| format!("no note has the id or title “{name}”"))
}

/// A color argument: `1` to `6`, `#rrggbb`, or `none` (no color).
pub fn parse_color(color: &str) -> Result<Option<String>, String> {
    let hex = color
        .strip_prefix('#')
        .is_some_and(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()));
    match color {
        "none" => Ok(None),
        "1" | "2" | "3" | "4" | "5" | "6" => Ok(Some(color.to_owned())),
        _ if hex => Ok(Some(color.to_owned())),
        _ => Err(format!(
            "“{color}” is not a color: use 1 to 6, #rrggbb or none"
        )),
    }
}

/// A new note's id: `wanted` if given (and unused), else a fresh one.
fn new_id(document: &Document, wanted: Option<&str>) -> Result<NodeId, String> {
    let Some(wanted) = wanted else {
        return Ok(NodeId::generate());
    };
    let id = NodeId::from(wanted);
    if wanted.trim().is_empty() {
        return Err("--id is empty".into());
    }
    if document.page(&id).is_some() || document.group(&id).is_some() {
        return Err(format!("the id “{wanted}” is taken"));
    }
    Ok(id)
}

/// Fails if a note is already titled `title`.
fn title_free(document: &Document, title: &str) -> Result<(), String> {
    if title.trim().is_empty() {
        return Err("a note needs a title".into());
    }
    match document.page_titled(title, &NodeId::from("")) {
        Some(_) => Err(format!(
            "a note is already titled “{}”: link to it instead",
            title.trim()
        )),
        None => Ok(()),
    }
}

/// Adds `page` to the document: in a free cell near `near` (else near
/// the note open most recently) when notes are arranged by hand, else
/// left to the automatic layout.
fn place(canvas: &mut Canvas, mut page: Page, near: Option<NodeId>) -> NodeId {
    let recent = canvas
        .open
        .iter()
        .find(|id| canvas.document.page(id).is_some())
        .cloned();
    let document = &mut canvas.document;
    if grid::arranged(document) {
        grid::pin(document);
        let anchor = near
            .or(recent)
            .and_then(|id| document.page(&id).and_then(Page::cell));
        let target = anchor.map_or(Cell { col: 0, row: 0 }, |c| Cell {
            col: c.col + 1,
            row: c.row,
        });
        page.set_cell(Some(free_cell_near(document, target)));
    }
    let id = page.id().clone();
    document.add_page(page);
    id
}

/// The free cell nearest `target` (no note in it, outside every group),
/// preferring cells to its right and below on a tie.
pub(crate) fn free_cell_near(document: &Document, target: Cell) -> Cell {
    let taken: HashSet<Cell> = grid::cells(document).into_values().collect();
    let free = |c: Cell| !taken.contains(&c) && grid::group_at(document, c).is_none();
    for cell in nearest(target) {
        if free(cell) {
            return cell;
        }
    }
    unreachable!("the grid is finite")
}

/// Cells by distance from `target`, right and down first on a tie,
/// without end.
fn nearest(target: Cell) -> impl Iterator<Item = Cell> {
    (0..).flat_map(move |r: i64| {
        let mut ring: Vec<Cell> = (-r..=r)
            .flat_map(|dc| (-r..=r).map(move |dr| (dc, dr)))
            .filter(|(dc, dr)| dc.abs().max(dr.abs()) == r)
            .map(|(dc, dr)| Cell {
                col: target.col + dc,
                row: target.row + dr,
            })
            .collect();
        ring.sort_by_key(|c| {
            let (dc, dr) = (c.col - target.col, c.row - target.row);
            (dc.abs() + dr.abs(), dc < 0, dr < 0, dr.abs(), dc.abs())
        });
        ring
    })
}

/// Adds a text note; returns its id.
pub fn add_note(
    canvas: &mut Canvas,
    title: &str,
    paragraphs: Vec<String>,
    id: Option<&str>,
    near: Option<NodeId>,
) -> Result<NodeId, String> {
    title_free(&canvas.document, title)?;
    let id = new_id(&canvas.document, id)?;
    let page = Page::from_parts(id, title.trim().to_owned(), paragraphs);
    Ok(place(canvas, page, near))
}

/// Adds a log note reading `input` (as typed: `./` from the canvas's
/// folder, `~/` home) with default contents `defaults`; returns its id.
#[allow(clippy::too_many_arguments)]
pub fn add_log(
    canvas: &mut Canvas,
    canvas_path: &Path,
    title: &str,
    input: &str,
    defaults: String,
    executable: bool,
    id: Option<&str>,
    near: Option<NodeId>,
) -> Result<NodeId, String> {
    title_free(&canvas.document, title)?;
    let id = new_id(&canvas.document, id)?;
    if input.trim().is_empty() {
        return Err("--input is empty".into());
    }
    let shared = canvas
        .document
        .pages()
        .iter()
        .any(|p| p.log().is_some_and(|l| l.input.trim() == input.trim()));
    if shared {
        return Err(format!("another log or file note already uses {input}"));
    }
    let resolved = resolve(input, canvas_path);
    if resolved.exists() {
        return Err(format!(
            "{input} already exists: a log note needs a file notegraph creates"
        ));
    }
    let mut log = Log::new(input.to_owned(), BTreeMap::new(), defaults);
    log.executable = executable;
    let page = Page::from_log(id, title.trim().to_owned(), log);
    Ok(place(canvas, page, near))
}

/// Adds a file note showing `input`; returns its id.
pub fn add_file(
    canvas: &mut Canvas,
    title: &str,
    input: &str,
    id: Option<&str>,
    near: Option<NodeId>,
) -> Result<NodeId, String> {
    title_free(&canvas.document, title)?;
    let id = new_id(&canvas.document, id)?;
    if input.trim().is_empty() {
        return Err("--input is empty".into());
    }
    let page = Page::from_log(id, title.trim().to_owned(), log::file(input.to_owned()));
    Ok(place(canvas, page, near))
}

/// `input` as a path: `~/` from the home folder, a relative one from
/// the canvas file's folder.
fn resolve(input: &str, canvas_path: &Path) -> PathBuf {
    if let Some(rest) = input.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    let path = Path::new(input);
    match canvas_path.parent() {
        Some(dir) if path.is_relative() => dir.join(path),
        _ => path.to_owned(),
    }
}

/// The paragraphs (lines) each paragraph-or-title end of `page` links
/// to on note `other`; links naming lines of `page`'s file note left out,
/// as the app leaves them out of that rule.
fn linked_lines(document: &Document, page: &NodeId, line: usize, other: &NodeId) -> Vec<usize> {
    document
        .links()
        .iter()
        .filter(|link| link.lines_on(page).is_none())
        .filter_map(|link| {
            let [a, b] = &link.ends;
            let (mine, theirs) = match (a.page == *page, b.page == *page) {
                (true, _) => (a, b),
                (_, true) => (b, a),
                _ => return None,
            };
            (theirs.page == *other && document.line_of(mine) == Some(line))
                .then(|| document.line_of(theirs))
                .flatten()
        })
        .collect()
}

/// The line of paragraph `para` of `page` (its title for `None`), or why
/// it can't be linked.
fn end_line(document: &Document, page: &NodeId, para: Option<usize>) -> Result<usize, String> {
    let note = document.page(page).expect("found");
    let Some(para) = para else {
        return Ok(0);
    };
    if note.log().is_some() {
        return Err(format!(
            "“{}” is a log or file note: link it as a whole \
             (or a file note's lines, with --from-lines or --to-lines)",
            note.shown_title()
        ));
    }
    let count = note.paragraphs().count();
    if para >= count {
        return Err(format!(
            "“{}” has {count} paragraphs (numbered from 0), not {}",
            note.title(),
            para + 1
        ));
    }
    Ok(note.line_of_paragraph(para))
}

/// Makes `page`'s end of link `id` name `lines` of the file note, or
/// fails if `page` is not a file note or that end already names others.
fn set_lines(
    document: &mut Document,
    id: LinkId,
    page: &NodeId,
    lines: Lines,
) -> Result<(), String> {
    let note = document.page(page).expect("found");
    let title = note.shown_title().into_owned();
    if !note.is_file_note() {
        return Err(format!(
            "“{title}” is not a file note: only a file note's lines can be linked"
        ));
    }
    let old = document.link(id).and_then(|l| l.lines_on(page));
    if old.is_some_and(|old| old != lines) {
        return Err(format!(
            "that paragraph already links to lines {} of “{title}”: \
             a paragraph links to one range of each file note",
            old.expect("checked")
        ));
    }
    if !document.set_link_lines(id, page, Some(lines)) {
        return Err(format!("could not link lines {lines} of “{title}”"));
    }
    Ok(())
}

/// Links paragraph (or title, for `None`) `a` to `b`, or fails with why
/// the app would merge or drop it. Linking what is already linked just
/// sets a missing label. Returns the link.
pub fn link(
    document: &mut Document,
    a: (&NodeId, Option<usize>),
    b: (&NodeId, Option<usize>),
    label: &str,
    color: Option<String>,
) -> Result<LinkId, String> {
    if a.0 == b.0 {
        return Err("a note can't link to itself".into());
    }
    let a_line = end_line(document, a.0, a.1)?;
    let b_line = end_line(document, b.0, b.1)?;
    let title = |id: &NodeId| document.page(id).expect("found").shown_title().into_owned();
    if document
        .link_between((a.0, a_line), (b.0, b_line))
        .is_none()
    {
        for (x, y) in [((a.0, a_line), (b.0, 0)), ((a.0, 0), (b.0, b_line))] {
            let other = x != (a.0, a_line) || y != (b.0, b_line);
            if other && document.link_between(x, y).is_some() {
                return Err(format!(
                    "“{}” and “{}” are already linked by a title, which covers this",
                    title(a.0),
                    title(b.0)
                ));
            }
        }
        for (mine, line, other, wanted) in [(a.0, a_line, b.0, b_line), (b.0, b_line, a.0, a_line)]
        {
            if linked_lines(document, mine, line, other)
                .iter()
                .any(|&l| l != wanted && l != 0)
            {
                return Err(format!(
                    "that end of “{}” already links to another paragraph of “{}”: \
                     a paragraph links to at most one paragraph of each note, so link the titles",
                    title(mine),
                    title(other)
                ));
            }
        }
    }
    let id = document
        .add_link((a.0, a_line), (b.0, b_line), label)
        .ok_or("could not link those notes")?;
    if color.is_some() {
        document.set_link_color(id, color);
    }
    Ok(id)
}

/// Links each of `notes` to the title-only note `tag`, adding it (near
/// the first note) if no note has that title.
pub fn tag_notes(canvas: &mut Canvas, tag: &str, notes: &[NodeId]) -> Result<(), String> {
    let tag_id = match canvas.document.page_titled(tag, &NodeId::from("")) {
        Some(id) => id.clone(),
        None => {
            title_free(&canvas.document, tag)?;
            let page = Page::from_parts(NodeId::generate(), tag.trim().to_owned(), Vec::new());
            place(canvas, page, notes.first().cloned())
        }
    };
    for note in notes {
        if *note == tag_id {
            continue;
        }
        link(
            &mut canvas.document,
            (note, None),
            (&tag_id, None),
            "",
            None,
        )?;
    }
    Ok(())
}

/// The cells `notes` take relative to each other, from (0, 0): one row
/// or column in the order given, else laid out by the links among them
/// as the automatic layout would with nothing else on the map.
fn shape(document: &Document, notes: &[NodeId], kind: GroupKind) -> Vec<(NodeId, Cell)> {
    let line = |i: usize| match kind {
        GroupKind::Row => Cell {
            col: i as i64,
            row: 0,
        },
        _ => Cell {
            col: 0,
            row: i as i64,
        },
    };
    if matches!(kind, GroupKind::Row | GroupKind::Column) {
        return notes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), line(i)))
            .collect();
    }
    let mut alone = document.clone();
    let others: Vec<NodeId> = alone
        .pages()
        .iter()
        .map(|p| p.id().clone())
        .filter(|id| !notes.contains(id))
        .collect();
    for id in others {
        alone.delete_page(&id);
    }
    let groups: Vec<NodeId> = alone.groups().iter().map(|g| g.id.clone()).collect();
    for id in groups {
        alone.remove_group(&id);
    }
    for id in notes {
        if let Some(page) = alone.page_mut(id) {
            page.set_cell(None);
        }
    }
    let cells = grid::cells(&alone);
    let min_col = cells.values().map(|c| c.col).min().unwrap_or(0);
    let min_row = cells.values().map(|c| c.row).min().unwrap_or(0);
    notes
        .iter()
        .filter_map(|n| {
            cells.get(n).map(|c| {
                let cell = Cell {
                    col: c.col - min_col,
                    row: c.row - min_row,
                };
                (n.clone(), cell)
            })
        })
        .collect()
}

/// The top left cell, nearest `target` (right and down first on a tie),
/// of a `width` by `height` rectangle holding no cell of `blocked` and
/// with a cell's clearance from every group but `own`.
pub(crate) fn blank_rect(
    document: &Document,
    width: i64,
    height: i64,
    target: Cell,
    blocked: &HashSet<Cell>,
    own: Option<&NodeId>,
) -> Cell {
    let fits = |at: Cell| {
        let inside = (0..width).all(|dc| {
            (0..height).all(|dr| {
                !blocked.contains(&Cell {
                    col: at.col + dc,
                    row: at.row + dr,
                })
            })
        });
        let clear = document.groups().iter().all(|g| {
            Some(&g.id) == own
                || g.to.col < at.col - 1
                || g.from.col > at.col + width
                || g.to.row < at.row - 1
                || g.from.row > at.row + height
        });
        inside && clear
    };
    nearest(target)
        .find(|&c| fits(c))
        .expect("the grid is finite")
}

/// Gathers `notes` into a new group labelled `label`: lays them out by
/// themselves (as the automatic layout would, or in a row or column),
/// finds the nearest blank rectangle for them (a
/// cell to the right of `near`, else round where the first note was) with
/// a cell's clearance from other groups, moves them there and adds the
/// box. They may leave groups they were in. Returns the group's id.
pub fn add_group(
    document: &mut Document,
    notes: &[NodeId],
    label: &str,
    color: Option<String>,
    kind: GroupKind,
    near: Option<&NodeId>,
) -> Result<NodeId, String> {
    let mut members: Vec<NodeId> = Vec::new();
    for note in notes {
        if !members.contains(note) {
            members.push(note.clone());
        }
    }
    if members.is_empty() {
        return Err("group add takes at least one NOTE".into());
    }
    grid::pin(document);
    let cells = grid::cells(document);
    let shape = shape(document, &members, kind);
    let width = shape.iter().map(|(_, c)| c.col).max().unwrap_or(0) + 1;
    let height = shape.iter().map(|(_, c)| c.row).max().unwrap_or(0) + 1;
    let target = match near {
        Some(near) => {
            let at = cells.get(near).copied().unwrap_or(Cell { col: 0, row: 0 });
            Cell {
                col: at.col + 1,
                row: at.row,
            }
        }
        None => cells
            .get(&members[0])
            .copied()
            .unwrap_or(Cell { col: 0, row: 0 }),
    };
    let blocked: HashSet<Cell> = cells
        .iter()
        .filter(|(id, _)| !members.contains(id) && Some(*id) != near)
        .map(|(_, c)| *c)
        .chain(near.and_then(|n| cells.get(n).copied()))
        .collect();
    let at = blank_rect(document, width, height, target, &blocked, None);
    for (id, cell) in &shape {
        if let Some(page) = document.page_mut(id) {
            page.set_cell(Some(Cell {
                col: at.col + cell.col,
                row: at.row + cell.row,
            }));
        }
    }
    let id = NodeId::generate();
    let mut group = Group::new(
        id.clone(),
        at,
        Cell {
            col: at.col + width - 1,
            row: at.row + height - 1,
        },
    );
    group.label = Some(label.to_owned()).filter(|l| !l.trim().is_empty());
    group.color = color;
    group.kind = kind;
    document.add_group(group);
    grid::normalize(document);
    Ok(id)
}

#[cfg(test)]
mod tests;
