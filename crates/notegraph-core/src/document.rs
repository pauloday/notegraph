//! The whole note graph: pages and the links between their paragraphs.
//!
//! A link joins two paragraphs of different pages and has no direction. A
//! link to a page's title (line 0) is a link to the whole page. Links can
//! carry a short text label.

use crate::buffer::ParagraphKey;
use crate::grid::{Group, GroupKind};
use crate::id::NodeId;
use crate::markdown;
use crate::page::Page;
use crate::settings::{BorderTheme, Wallpaper};

/// One end of a link: a paragraph, named by its key so the link follows
/// it through edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct End {
    pub page: NodeId,
    pub key: ParagraphKey,
}

/// Names a link for as long as the document is loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LinkId(u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub id: LinkId,
    pub ends: [End; 2],
    pub label: String,
    /// The link's color, as a canvas file gives it: a preset `"1"` to
    /// `"6"` or `#rrggbb`.
    pub color: Option<String>,
}

/// A link seen from one paragraph: the paragraph at its other end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub link: LinkId,
    pub page: NodeId,
    pub line: usize,
}

/// A checkbox paragraph of a note: where it is and what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkbox {
    /// The note holding it.
    pub page: NodeId,
    /// Its paragraph's key, so the checkbox is found again through
    /// edits (see [`Document::line_of`]).
    pub key: ParagraphKey,
    /// Whether it is ticked.
    pub checked: bool,
    /// The item's text, after its list marker and checkbox.
    pub text: String,
}

/// All pages of one file, in creation order, and their links.
#[derive(Debug, Clone)]
pub struct Document {
    pages: Vec<Page>,
    links: Vec<Link>,
    next_link: u32,
    /// Boxes round cells of the grid, drawn behind the notes.
    groups: Vec<Group>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// A document with one empty page, like a fresh notepad.
    pub fn new() -> Self {
        Self::from_pages(Vec::new())
    }

    /// A document holding `pages` and no links; an empty list gets one
    /// empty page.
    /// Adds an existing page, keeping its id: for moving a note from
    /// another canvas file.
    pub fn add_page(&mut self, page: Page) {
        self.pages.push(page);
    }

    pub fn from_pages(mut pages: Vec<Page>) -> Self {
        if pages.is_empty() {
            pages.push(Page::new(NodeId::generate()));
        }
        Self {
            pages,
            links: Vec::new(),
            next_link: 0,
            groups: Vec::new(),
        }
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub(crate) fn groups_mut(&mut self) -> &mut [Group] {
        &mut self.groups
    }

    /// Adds `group`, under any it overlaps.
    pub fn add_group(&mut self, group: Group) {
        self.groups.push(group);
    }

    /// Removes group `id`, never the notes in it. Whether it existed.
    pub fn remove_group(&mut self, id: &NodeId) -> bool {
        let before = self.groups.len();
        self.groups.retain(|g| g.id != *id);
        self.groups.len() != before
    }

    /// Group `id`, if there is one.
    pub fn group(&self, id: &NodeId) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == *id)
    }

    /// Gives group `id` its own background, or the map's (`None`).
    pub fn set_group_background(&mut self, id: &NodeId, background: Option<Wallpaper>) {
        if let Some(group) = self.groups.iter_mut().find(|g| g.id == *id) {
            group.background = background;
        }
    }

    /// Names group `id` (`None` or blank: no name).
    pub fn set_group_label(&mut self, id: &NodeId, label: Option<String>) {
        let label = label.filter(|l| !l.trim().is_empty());
        if let Some(group) = self.groups.iter_mut().find(|g| g.id == *id) {
            group.label = label;
        }
    }

    pub fn set_group_color(&mut self, id: &NodeId, color: Option<String>) {
        if let Some(group) = self.groups.iter_mut().find(|g| g.id == *id) {
            group.color = color;
        }
    }

    /// Gives group `id` its layout [`GroupKind`].
    pub fn set_group_kind(&mut self, id: &NodeId, kind: GroupKind) {
        if let Some(group) = self.groups.iter_mut().find(|g| g.id == *id) {
            group.kind = kind;
        }
    }

    /// Gives group `id` its own border theme, or the default (rounded)
    /// back when `None`.
    pub fn set_group_border(&mut self, id: &NodeId, border: Option<BorderTheme>) {
        if let Some(group) = self.groups.iter_mut().find(|g| g.id == *id) {
            group.border = border;
        }
    }

    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// Every checkbox paragraph in the document, in document order:
    /// pages in creation order, each its paragraphs top to bottom (a
    /// log note's locked header excluded; headings, table rows and
    /// plain paragraphs have no checkbox).
    pub fn checkboxes(&self) -> Vec<Checkbox> {
        let mut out = Vec::new();
        for page in &self.pages {
            for line in page.body_start()..page.buffer().line_count() {
                let text = page.buffer().line(line);
                let paragraph = markdown::parse(text);
                let Some(check) = paragraph.check else {
                    continue;
                };
                out.push(Checkbox {
                    page: page.id().clone(),
                    key: page.key(line),
                    checked: check.checked,
                    text: text.chars().skip(paragraph.hang).collect(),
                });
            }
        }
        out
    }

    /// The input files of every log or file note, for choosing a title
    /// that tells same-named files apart.
    pub fn input_paths(&self) -> Vec<&str> {
        self.pages
            .iter()
            .filter_map(|p| p.log())
            .map(|log| log.input.trim())
            .filter(|input| !input.is_empty())
            .collect()
    }

    /// What an untitled log or file note goes by, choosing as much of its
    /// path as tells it apart from the other log and file notes: `log: `
    /// and the path, or just the path.
    pub fn title_hint<'a>(&'a self, page: &'a Page) -> Option<String> {
        let log = page.log().filter(|_| page.title().trim().is_empty())?;
        let input = log.input.trim().trim_end_matches('/');
        if input.is_empty() {
            return None;
        }
        let paths = self.input_paths();
        let name = crate::log::display_path(input, &paths);
        Some(match log.kind {
            crate::log::Kind::Log => format!("log: {name}"),
            crate::log::Kind::File => name,
        })
    }

    /// `page`'s title, or its [`Self::title_hint`] when it is an untitled
    /// log or file note.
    pub fn shown_title<'a>(&'a self, page: &'a Page) -> std::borrow::Cow<'a, str> {
        match self.title_hint(page) {
            Some(hint) => hint.into(),
            None => page.title().into(),
        }
    }

    /// How `page` is named in lists (the index, pickers, the checklist):
    /// its [shown title](Self::shown_title), or for an untitled note
    /// `Untitled: ` and the start of its first paragraph with text, so
    /// untitled notes can be told apart; `Untitled` when it has none.
    pub fn list_label(&self, page: &Page) -> String {
        const SHOWN: usize = 40;
        let title = self.shown_title(page);
        let title = title.trim();
        if !title.is_empty() {
            return title.to_owned();
        }
        let first = page.buffer().lines()[1..]
            .iter()
            .map(|line| line.trim())
            .find(|line| !line.is_empty());
        match first {
            Some(text) if text.chars().count() > SHOWN => {
                let start: String = text.chars().take(SHOWN).collect();
                format!("Untitled: {}…", start.trim_end())
            }
            Some(text) => format!("Untitled: {text}"),
            None => "Untitled".to_owned(),
        }
    }

    pub fn page(&self, id: &NodeId) -> Option<&Page> {
        self.pages.iter().find(|p| p.id() == id)
    }

    pub fn page_mut(&mut self, id: &NodeId) -> Option<&mut Page> {
        self.pages.iter_mut().find(|p| p.id() == id)
    }

    /// Adds an empty log note (see [`crate::log`]) and returns its id.
    pub fn create_log_page(&mut self) -> NodeId {
        let id = NodeId::generate();
        self.pages.push(Page::new_log(id.clone(), String::new()));
        id
    }

    /// Adds an empty file note (see [`crate::log`]) and returns its id.
    pub fn create_file_page(&mut self) -> NodeId {
        let id = NodeId::generate();
        self.pages.push(Page::new_file(id.clone(), String::new()));
        id
    }

    /// Adds an empty page and returns its id.
    pub fn create_page(&mut self) -> NodeId {
        let id = NodeId::generate();
        self.pages.push(Page::new(id.clone()));
        id
    }

    pub fn links(&self) -> &[Link] {
        &self.links
    }

    pub fn link(&self, id: LinkId) -> Option<&Link> {
        self.links.iter().find(|l| l.id == id)
    }

    /// The links with an end at `line` of `page`, in the order made.
    pub fn links_at<'a>(&'a self, page: &'a NodeId, line: usize) -> impl Iterator<Item = &'a Link> {
        self.links
            .iter()
            .filter(move |l| l.ends.iter().any(|e| self.resolves_to(e, page, line)))
    }

    /// The line `end` names now, if its page still exists.
    pub fn line_of(&self, end: &End) -> Option<usize> {
        self.page(&end.page)?.line_of(end.key)
    }

    /// The end naming `line` of `page`.
    fn end_at(&self, page: &NodeId, line: usize) -> Option<End> {
        let p = self.page(page)?;
        (line < p.buffer().line_count()).then(|| End {
            page: page.clone(),
            key: p.key(line),
        })
    }

    /// Whether `end` names `line` of `page` as a paragraph: a link end on a
    /// list's parent line covers the whole list (see
    /// [`Page::paragraph_range`]), one on a list item covers that item and
    /// its nested list, one anywhere else covers its line alone.
    fn resolves_to(&self, end: &End, page: &NodeId, line: usize) -> bool {
        if end.page != *page {
            return false;
        }
        let Some(anchor) = self.line_of(end) else {
            return false;
        };
        let Some(p) = self.page(page) else {
            return false;
        };
        let (first, last) = p.paragraph_range(anchor);
        (first..=last).contains(&line)
    }

    /// The link joining `a` and `b` (page, line pairs), in either order.
    pub fn link_between(&self, a: (&NodeId, usize), b: (&NodeId, usize)) -> Option<LinkId> {
        self.links
            .iter()
            .find(|l| {
                let [x, y] = &l.ends;
                (self.resolves_to(x, a.0, a.1) && self.resolves_to(y, b.0, b.1))
                    || (self.resolves_to(x, b.0, b.1) && self.resolves_to(y, a.0, a.1))
            })
            .map(|l| l.id)
    }

    /// Links paragraph `a` to paragraph `b` (page, line pairs; line 0 is
    /// the whole page). Returns the link, or the one already joining them.
    /// Paragraphs of the same page are not linked.
    ///
    /// A paragraph links to at most one paragraph of another page: if `a`
    /// is already linked to a different paragraph of `b`'s page, both are
    /// replaced by one link to that page's title (and the same the other
    /// way round). The new link keeps `label`, or else a replaced link's.
    pub fn add_link(
        &mut self,
        a: (&NodeId, usize),
        b: (&NodeId, usize),
        label: &str,
    ) -> Option<LinkId> {
        if a.0 == b.0 {
            return None;
        }
        let (mut a_line, mut b_line) = (a.1, b.1);
        self.end_at(a.0, a_line)?;
        self.end_at(b.0, b_line)?;
        let mut label = label.to_owned();
        // Each pass widens a side to its title, so this ends.
        loop {
            // The same link, or one to the other page's title, already
            // covers the request.
            let covering = [
                ((a.0, a_line), (b.0, b_line)),
                ((a.0, a_line), (b.0, 0)),
                ((a.0, 0), (b.0, b_line)),
            ];
            if let Some(id) = covering.iter().find_map(|&(x, y)| self.link_between(x, y)) {
                if self.link(id).is_some_and(|l| l.label.trim().is_empty()) {
                    self.set_label(id, &label);
                }
                return Some(id);
            }
            let rivals = self.rivals((a.0, a_line), (b.0, b_line));
            let rivals_back = self.rivals((b.0, b_line), (a.0, a_line));
            if rivals.is_empty() && rivals_back.is_empty() {
                break;
            }
            for (rival, other_line) in [(rivals, &mut b_line), (rivals_back, &mut a_line)] {
                if rival.is_empty() {
                    continue;
                }
                *other_line = 0;
                for c in rival {
                    if let Some(link) = self.remove_link(c.link) {
                        if label.trim().is_empty() {
                            label = link.label;
                        }
                    }
                }
            }
        }
        let ends = [self.end_at(a.0, a_line)?, self.end_at(b.0, b_line)?];
        let id = LinkId(self.next_link);
        self.next_link += 1;
        self.links.push(Link {
            id,
            ends,
            label,
            color: None,
        });
        Some(id)
    }

    /// Links from paragraph `from` to a paragraph of `to`'s page other
    /// than `to` itself: what linking `from` to `to` would duplicate.
    fn rivals(&self, from: (&NodeId, usize), to: (&NodeId, usize)) -> Vec<Connection> {
        self.connections_at(from.0, from.1)
            .into_iter()
            .filter(|c| c.page == *to.0 && c.line != to.1)
            .collect()
    }

    /// Removes link `id`, returning it.
    pub fn remove_link(&mut self, id: LinkId) -> Option<Link> {
        let index = self.links.iter().position(|l| l.id == id)?;
        Some(self.links.remove(index))
    }

    pub fn set_label(&mut self, id: LinkId, label: &str) {
        if let Some(link) = self.links.iter_mut().find(|l| l.id == id) {
            link.label = label.to_owned();
        }
    }

    /// Gives link `id` `color` (see [`Link::color`]), or none.
    pub fn set_link_color(&mut self, id: LinkId, color: Option<String>) {
        if let Some(link) = self.links.iter_mut().find(|l| l.id == id) {
            link.color = color;
        }
    }

    /// Creates an empty page linked (as a whole) to paragraph `line` of
    /// `from`, and returns its id. It is seated in every group `from` is
    /// in (see [`crate::grid::seat_with`]).
    pub fn create_linked_page(&mut self, from: &NodeId, line: usize) -> Option<NodeId> {
        self.end_at(from, line)?;
        let target = self.create_page();
        self.add_link((from, line), (&target, 0), "");
        crate::grid::seat_with(self, &target, from);
        Some(target)
    }

    /// Moves the paragraph `key` of `page` into a new page, titled with
    /// it, and returns the new page's id. A heading takes its whole
    /// section along, to the next heading of its level. If `link`, the new
    /// page is linked to the paragraph's old place: the link keeps the
    /// old key, which follows the removal to the neighbouring line (see
    /// [`crate::buffer::TextBuffer::line_of`]), and seated in every group
    /// `page` is in (see [`crate::grid::seat_with`]). `None` for the title
    /// line, a log note's header, an empty paragraph or a key the page
    /// does not have.
    pub fn extract_paragraph(
        &mut self,
        page: &NodeId,
        key: ParagraphKey,
        link: bool,
    ) -> Option<NodeId> {
        let source = self.page(page)?;
        let line = source.line_of(key)?;
        let old_key = source.key(line);
        let target = if source.section_range(line).is_some() {
            self.extract_section(page, line)?
        } else {
            let text = self.page_mut(page)?.take_paragraph(key)?;
            let target = NodeId::generate();
            self.pages
                .push(Page::from_parts(target.clone(), text, Vec::new()));
            target
        };
        if link {
            let title_key = self.page(&target).map(|p| p.key(0))?;
            let id = LinkId(self.next_link);
            self.next_link += 1;
            self.links.push(Link {
                id,
                ends: [
                    End {
                        page: page.clone(),
                        key: old_key,
                    },
                    End {
                        page: target.clone(),
                        key: title_key,
                    },
                ],
                label: String::new(),
                color: None,
            });
            crate::grid::seat_with(self, &target, page);
        }
        Some(target)
    }

    /// Moves the section that heading `line` of `page` starts (see
    /// [`Page::section_range`]) into a new page, titled with the
    /// heading's text, the rest its paragraphs, and returns the new
    /// page's id. Blank lines that ended the section leave the source
    /// but do not reach the new page. Links to the section's paragraphs
    /// move with them; links to the heading stay, as for any paragraph.
    fn extract_section(&mut self, page: &NodeId, line: usize) -> Option<NodeId> {
        let source = self.page(page)?;
        let (first, last) = source.section_range(line)?;
        // Each link end on the section's text, by its line in the section.
        let mut moving = Vec::new();
        for (i, l) in self.links.iter().enumerate() {
            for (side, end) in l.ends.iter().enumerate() {
                if end.page != *page {
                    continue;
                }
                if let Some(at) = source
                    .line_of(end.key)
                    .filter(|at| (first + 1..=last).contains(at))
                {
                    moving.push((i, side, at - first));
                }
            }
        }
        let key = source.key(first);
        let mut lines = self.page_mut(page)?.take_section(key)?;
        while lines.len() > 1 && lines.last().is_some_and(|(_, t)| t.trim().is_empty()) {
            lines.pop();
        }
        let mut texts = lines.into_iter().map(|(_, text)| text);
        let heading = texts.next()?;
        let title = markdown::heading(&heading).map_or(heading.as_str(), |(_, t)| t);
        let target = NodeId::generate();
        let new_page = Page::from_parts(target.clone(), title.to_owned(), texts.collect());
        for (i, side, offset) in moving {
            if offset < new_page.buffer().line_count() {
                self.links[i].ends[side] = End {
                    page: target.clone(),
                    key: new_page.key(offset),
                };
            }
        }
        self.pages.push(new_page);
        Some(target)
    }

    /// Every link at `line` of `page`, seen from there.
    fn connections_at(&self, page: &NodeId, line: usize) -> Vec<Connection> {
        self.links
            .iter()
            .filter_map(|l| {
                let [x, y] = &l.ends;
                let other = if self.resolves_to(x, page, line) {
                    y
                } else if self.resolves_to(y, page, line) {
                    x
                } else {
                    return None;
                };
                Some(Connection {
                    link: l.id,
                    page: other.page.clone(),
                    line: self.line_of(other)?,
                })
            })
            .collect()
    }

    /// What paragraph `line` of `page` is connected to: links to that
    /// paragraph and links to the whole page. Title-only pages (tags) come
    /// first, then other pages; each group lists the paragraph's links
    /// before the page's. Two links that show the same paragraph (which
    /// joining lines can cause) are listed once.
    pub fn connections(&self, page: &NodeId, line: usize) -> Vec<Connection> {
        let mut levels = vec![self.connections_at(page, 0)];
        if line > 0 {
            levels.insert(0, self.connections_at(page, line));
        }
        let is_tag = |c: &Connection| self.page(&c.page).is_some_and(Page::is_title_only);
        let mut ordered: Vec<Connection> = Vec::new();
        for tags in [true, false] {
            for level in &levels {
                for c in level.iter().filter(|c| is_tag(c) == tags) {
                    let shown = ordered.iter().any(|o| o.page == c.page && o.line == c.line);
                    if !shown {
                        ordered.push(c.clone());
                    }
                }
            }
        }
        ordered
    }

    /// The notes linked to `page` from any of its paragraphs (or its
    /// title), each once.
    pub fn linked_pages(&self, page: &NodeId) -> Vec<&NodeId> {
        let mut pages: Vec<&NodeId> = Vec::new();
        for [a, b] in self.links.iter().map(|l| &l.ends) {
            let other = match (a.page == *page, b.page == *page) {
                (true, _) => &b.page,
                (false, true) => &a.page,
                (false, false) => continue,
            };
            if !pages.contains(&other) {
                pages.push(other);
            }
        }
        pages
    }

    /// Every connection of `page`, with the line of `page` it is at:
    /// the links to the whole page (its title, line 0) first, then each
    /// paragraph's in paragraph order. Within a line, title-only pages
    /// (tags) come first; two links there that show the same paragraph
    /// are listed once.
    pub fn all_connections(&self, page: &NodeId) -> Vec<(usize, Connection)> {
        let is_tag = |c: &Connection| self.page(&c.page).is_some_and(Page::is_title_only);
        let mut all = Vec::new();
        for line in self.linked_lines(page) {
            let at = self.connections_at(page, line);
            let mut ordered: Vec<Connection> = Vec::new();
            for tags in [true, false] {
                for c in at.iter().filter(|c| is_tag(c) == tags) {
                    if !ordered.iter().any(|o| o.page == c.page && o.line == c.line) {
                        ordered.push(c.clone());
                    }
                }
            }
            all.extend(ordered.into_iter().map(|c| (line, c)));
        }
        all
    }

    /// The lines of `page` with a link, in order, each once.
    pub fn linked_lines(&self, page: &NodeId) -> Vec<usize> {
        let mut lines: Vec<usize> = self
            .links
            .iter()
            .flat_map(|l| &l.ends)
            .filter(|end| end.page == *page)
            .filter_map(|end| self.line_of(end))
            .collect();
        lines.sort_unstable();
        lines.dedup();
        lines
    }

    /// The titles of notes other than `except` that hold `typed`, in any
    /// case, best first: the same title, then titles starting with it,
    /// then the rest, each in document order. Untitled notes are left
    /// out.
    pub fn titles_holding(&self, typed: &str, except: &NodeId) -> Vec<&str> {
        let typed = typed.trim().to_lowercase();
        if typed.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u8, &str)> = self
            .pages
            .iter()
            .filter(|p| p.id() != except)
            .filter_map(|p| {
                let title = p.title().trim();
                let lower = title.to_lowercase();
                let rank = if lower == typed {
                    0
                } else if lower.starts_with(&typed) {
                    1
                } else if lower.contains(&typed) {
                    2
                } else {
                    return None;
                };
                Some((rank, title))
            })
            .collect();
        found.sort_by_key(|&(rank, _)| rank);
        found.into_iter().map(|(_, title)| title).collect()
    }

    /// The note other than `except` titled `title`, in any case and
    /// ignoring spaces at either end. Titles are unique within a file:
    /// typing a note's title into another note leads to it.
    pub fn page_titled(&self, title: &str, except: &NodeId) -> Option<&NodeId> {
        let title = title.trim().to_lowercase();
        if title.is_empty() {
            return None;
        }
        self.pages
            .iter()
            .find(|p| p.id() != except && p.title().trim().to_lowercase() == title)
            .map(Page::id)
    }

    /// Folds note `from` into note `into`: every link of `from` is moved
    /// to `into`'s title (keeping its label and color), and `from` is
    /// deleted. For a title-only note (a tag) typed with the title of one
    /// that already exists, which nothing is lost by. Returns whether it
    /// was done.
    pub fn merge_into(&mut self, from: &NodeId, into: &NodeId) -> bool {
        if from == into || self.page(from).is_none() || self.page(into).is_none() {
            return false;
        }
        let moved: Vec<Link> = self
            .links
            .iter()
            .filter(|l| l.ends.iter().any(|e| e.page == *from))
            .cloned()
            .collect();
        self.delete_page(from);
        for link in moved {
            let Some(other) = link.ends.iter().find(|e| e.page != *from) else {
                continue;
            };
            let Some(line) = self.line_of(other) else {
                continue;
            };
            let other = other.page.clone();
            if let Some(id) = self.add_link((&other, line), (into, 0), &link.label) {
                if link.color.is_some() && self.link(id).is_some_and(|l| l.color.is_none()) {
                    self.set_link_color(id, link.color.clone());
                }
            }
        }
        true
    }

    /// Deletes page `id` and every link to it. Returns whether it existed.
    pub fn delete_page(&mut self, id: &NodeId) -> bool {
        let before = self.pages.len();
        self.pages.retain(|p| p.id() != id);
        if self.pages.len() == before {
            return false;
        }
        self.links.retain(|l| l.ends.iter().all(|e| e.page != *id));
        true
    }

    /// A copy without empty pages (see [`Page::is_empty`]) or links to
    /// them; possibly with no pages at all. Used when saving, so empty
    /// notes are never written.
    pub(crate) fn without_empty_pages(&self) -> Document {
        let mut copy = self.clone();
        for page in self.pages.iter().filter(|p| p.is_empty()) {
            copy.delete_page(page.id());
        }
        copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cursor, EditCommand};

    fn titled(doc: &mut Document, text: &str) -> NodeId {
        let id = doc.create_page();
        doc.page_mut(&id).unwrap().insert(text);
        id
    }

    fn pages(connections: &[Connection]) -> Vec<(&NodeId, usize)> {
        connections.iter().map(|c| (&c.page, c.line)).collect()
    }

    #[test]
    fn linked_pages_lists_each_note_at_the_other_end_once() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none\ntwo");
        let a = titled(&mut doc, "A");
        let b = titled(&mut doc, "B");
        let apart = titled(&mut doc, "Apart");
        doc.add_link((&root, 1), (&a, 0), "").unwrap();
        doc.add_link((&b, 0), (&root, 2), "").unwrap();
        doc.add_link((&root, 2), (&a, 0), "").unwrap();
        doc.add_link((&a, 0), (&b, 0), "").unwrap();
        fn sorted(mut pages: Vec<&NodeId>) -> Vec<&NodeId> {
            pages.sort();
            pages
        }
        assert_eq!(sorted(doc.linked_pages(&root)), sorted(vec![&a, &b]));
        assert_eq!(sorted(doc.linked_pages(&a)), sorted(vec![&root, &b]));
        assert!(doc.linked_pages(&apart).is_empty());
    }

    #[test]
    fn all_connections_list_whole_note_links_then_each_paragraphs_in_order() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none\ntwo");
        let a = titled(&mut doc, "A\nbody");
        let b = titled(&mut doc, "B\nbody");
        let c = titled(&mut doc, "C\nbody");
        let tag = titled(&mut doc, "Tag");
        doc.add_link((&root, 2), (&a, 1), "").unwrap();
        doc.add_link((&root, 1), (&b, 0), "").unwrap();
        doc.add_link((&root, 0), (&c, 0), "").unwrap();
        doc.add_link((&root, 2), (&tag, 0), "").unwrap();
        let all: Vec<_> = doc
            .all_connections(&root)
            .into_iter()
            .map(|(line, c)| (line, c.page, c.line))
            .collect();
        assert_eq!(
            all,
            [
                (0, c.clone(), 0),
                (1, b.clone(), 0),
                (2, tag.clone(), 0),
                (2, a.clone(), 1)
            ],
            "the whole note's first, then paragraph by paragraph, tags first"
        );
    }

    #[test]
    fn titles_holding_ranks_the_same_title_then_starts_then_the_rest() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("rust");
        titled(&mut doc, "Trust");
        titled(&mut doc, "Rustacean");
        titled(&mut doc, "RUST");
        titled(&mut doc, "Go");
        titled(&mut doc, "");
        assert_eq!(
            doc.titles_holding(" Rust ", &root),
            ["RUST", "Rustacean", "Trust"]
        );
        assert!(doc.titles_holding("  ", &root).is_empty());
    }

    #[test]
    fn page_titled_finds_another_note_by_title_in_any_case() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Ideas");
        let other = titled(&mut doc, "Rust\nbody");
        assert_eq!(doc.page_titled(" rust ", &root), Some(&other));
        assert_eq!(doc.page_titled("Rust", &other), None, "not itself");
        assert_eq!(doc.page_titled("Ideas", &other), Some(&root));
        assert_eq!(doc.page_titled("", &other), None);
    }

    #[test]
    fn merging_a_tag_moves_its_links_to_the_existing_note() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none");
        let tag = titled(&mut doc, "Rust");
        let existing = titled(&mut doc, "rust\nabout it");
        let first = doc.add_link((&root, 1), (&tag, 0), "uses").unwrap();
        doc.set_link_color(first, Some("2".into()));
        // Already linked to the existing note: the merge keeps one link.
        let other = titled(&mut doc, "Other\ntext");
        doc.add_link((&other, 1), (&existing, 0), "").unwrap();
        doc.add_link((&other, 1), (&tag, 0), "").unwrap();
        assert!(doc.merge_into(&tag, &existing));
        assert!(doc.page(&tag).is_none());
        assert_eq!(doc.links().len(), 2);
        let moved = doc.link_between((&root, 1), (&existing, 0)).unwrap();
        let moved = doc.link(moved).unwrap();
        assert_eq!(moved.label, "uses");
        assert_eq!(moved.color.as_deref(), Some("2"));
        assert!(doc.link_between((&other, 1), (&existing, 0)).is_some());
        assert!(!doc.merge_into(&existing, &existing));
    }

    #[test]
    fn a_blank_group_label_clears_it() {
        let mut doc = Document::new();
        let id = NodeId::from("g");
        let cell = crate::grid::Cell { col: 0, row: 0 };
        doc.add_group(Group::new(id.clone(), cell, cell));
        doc.set_group_label(&id, Some("Plans".into()));
        assert_eq!(doc.group(&id).unwrap().label.as_deref(), Some("Plans"));
        assert!(doc.group(&NodeId::from("other")).is_none());
        doc.set_group_label(&id, Some("  ".into()));
        assert_eq!(doc.groups()[0].label, None);
    }

    #[test]
    fn new_document_has_one_empty_page() {
        let doc = Document::new();
        assert_eq!(doc.pages().len(), 1);
        assert_eq!(doc.pages()[0].title(), "");
        assert!(doc.links().is_empty());
    }

    #[test]
    fn checkboxes_lists_every_task_in_document_order() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert(
            "Root\n- [ ] milk\n- [x] eggs\n  - [ ] nested\nplain\n# heading\n1. [ ] numbered",
        );
        let other = titled(&mut doc, "Other\n* [X] done star");
        let boxes = doc.checkboxes();
        let shown: Vec<(&NodeId, bool, &str)> = boxes
            .iter()
            .map(|c| (&c.page, c.checked, c.text.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                (&root, false, "milk"),
                (&root, true, "eggs"),
                (&root, false, "nested"),
                (&root, false, "numbered"),
                (&other, true, "done star"),
            ],
            "nested items count, plain and heading lines do not"
        );
        // Each names its paragraph by key, found again after an edit.
        for c in &boxes {
            let page = doc.page(&c.page).unwrap();
            let line = page.line_of(c.key).unwrap();
            assert!(page.buffer().line(line).contains(&c.text));
        }
    }

    #[test]
    fn toggling_a_listed_checkbox_through_the_page_updates_the_source() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\n- [ ] milk");
        let key = doc.checkboxes()[0].key;
        let page = doc.page_mut(&root).unwrap();
        let line = page.line_of(key).unwrap();
        assert!(page.toggle_check(line));
        assert!(doc.checkboxes()[0].checked);
        assert_eq!(doc.checkboxes()[0].text, "milk");
        // Toggled back through the same key.
        let page = doc.page_mut(&root).unwrap();
        let line = page.line_of(key).unwrap();
        assert!(page.toggle_check(line));
        assert!(!doc.checkboxes()[0].checked);
    }

    #[test]
    fn links_have_no_direction_and_are_made_once() {
        let mut doc = Document::new();
        let a = titled(&mut doc, "A\none\ntwo");
        let b = titled(&mut doc, "B\nthree");
        let link = doc.add_link((&a, 1), (&b, 1), "why").unwrap();
        assert_eq!(doc.add_link((&b, 1), (&a, 1), ""), Some(link));
        assert_eq!(doc.link_between((&b, 1), (&a, 1)), Some(link));
        assert_eq!(doc.links().len(), 1);
        assert_eq!(doc.link(link).unwrap().label, "why");
        assert_eq!(doc.add_link((&a, 1), (&a, 2), ""), None, "same page");
        assert_eq!(doc.add_link((&a, 9), (&b, 1), ""), None, "no such line");
    }

    #[test]
    fn links_at_a_paragraph_are_those_with_an_end_there() {
        let mut doc = Document::new();
        let a = titled(&mut doc, "A\none\ntwo");
        let b = titled(&mut doc, "B\nfour");
        let c = titled(&mut doc, "C");
        let d = titled(&mut doc, "D");
        let first = doc.add_link((&a, 1), (&b, 1), "").unwrap();
        let second = doc.add_link((&c, 0), (&a, 1), "").unwrap();
        doc.add_link((&a, 2), (&d, 0), "").unwrap();
        let at = |page: &NodeId, line| doc.links_at(page, line).map(|l| l.id).collect::<Vec<_>>();
        assert_eq!(at(&a, 1), [first, second]);
        assert_eq!(at(&b, 1), [first]);
        assert_eq!(at(&a, 0), [], "a paragraph's links are not the title's");
    }

    #[test]
    fn linked_lines_lists_each_linked_line_of_a_page_once() {
        let mut doc = Document::new();
        let a = titled(&mut doc, "A\none\ntwo\nthree");
        let b = titled(&mut doc, "B\nfour");
        let c = titled(&mut doc, "C");
        doc.add_link((&a, 3), (&b, 1), "").unwrap();
        doc.add_link((&a, 1), (&b, 0), "").unwrap();
        doc.add_link((&c, 0), (&a, 3), "").unwrap();
        assert_eq!(doc.linked_lines(&a), vec![1, 3]);
        assert_eq!(doc.linked_lines(&b), vec![0, 1]);
        assert_eq!(doc.linked_lines(&c), vec![0]);
    }

    #[test]
    fn a_new_linked_page_is_linked_as_a_whole() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nthought");
        let first = doc.create_linked_page(&root, 1).unwrap();
        let second = doc.create_linked_page(&root, 1).unwrap();
        assert_ne!(first, second);
        assert!(doc.link_between((&root, 1), (&first, 0)).is_some());
        let found = doc.connections(&root, 1);
        assert_eq!(pages(&found), [(&first, 0), (&second, 0)]);
        assert_eq!(pages(&doc.connections(&first, 0)), [(&root, 1)]);
    }

    #[test]
    fn connections_list_tags_first_then_paragraph_before_page() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nidea");
        let tag = titled(&mut doc, "Tag");
        let note = titled(&mut doc, "Note\nbody");
        let page_tag = titled(&mut doc, "Page tag");
        let page_note = titled(&mut doc, "Page note\nbody");
        doc.add_link((&root, 0), (&page_note, 0), "");
        doc.add_link((&root, 1), (&note, 1), "");
        doc.add_link((&root, 0), (&page_tag, 0), "");
        doc.add_link((&root, 1), (&tag, 0), "");
        let found = doc.connections(&root, 1);
        assert_eq!(
            pages(&found),
            [(&tag, 0), (&page_tag, 0), (&note, 1), (&page_note, 0)]
        );
        let title = doc.connections(&root, 0);
        assert_eq!(pages(&title), [(&page_tag, 0), (&page_note, 0)]);
    }

    #[test]
    fn two_paragraphs_linking_one_paragraph_become_the_whole_note() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nidea\nmore");
        let note = titled(&mut doc, "Note\nbody");
        let first = doc.add_link((&root, 1), (&note, 1), "").unwrap();
        doc.add_link((&root, 2), (&note, 1), "").unwrap();
        // That made the note paragraph link the whole root note.
        assert_eq!(pages(&doc.connections(&note, 1)), [(&root, 0)]);
        assert!(doc.link(first).is_none());
    }

    #[test]
    fn a_paragraph_links_to_one_paragraph_per_page() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nidea\nmore");
        let note = titled(&mut doc, "Note\none\ntwo");
        let first = doc.add_link((&root, 1), (&note, 1), "why").unwrap();
        // A second paragraph of the same note: the whole note instead.
        let whole = doc.add_link((&root, 1), (&note, 2), "").unwrap();
        assert!(doc.link(first).is_none(), "replaced");
        assert_eq!(pages(&doc.connections_at(&root, 1)), [(&note, 0)]);
        assert_eq!(doc.link(whole).unwrap().label, "why", "the label is kept");
        // Linking the whole note again changes nothing.
        assert_eq!(doc.add_link((&root, 1), (&note, 1), ""), Some(whole));
        assert_eq!(doc.links().len(), 1);
        // A paragraph linked to the whole note is linked to all of it.
        assert_eq!(doc.add_link((&note, 2), (&root, 1), ""), Some(whole));
        // Other paragraphs are independent.
        let other = doc.add_link((&root, 2), (&note, 2), "").unwrap();
        assert_eq!(pages(&doc.connections_at(&root, 2)), [(&note, 2)]);
        assert!(doc.link(whole).is_some() && doc.link(other).is_some());
    }

    #[test]
    fn links_follow_their_paragraphs_through_edits() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nidea");
        let other = titled(&mut doc, "Other");
        doc.add_link((&root, 1), (&other, 0), "");

        let page = doc.page_mut(&root).unwrap();
        page.set_cursor(Cursor { line: 1, col: 0 });
        page.apply(EditCommand::Newline, 90);
        assert_eq!(pages(&doc.connections(&other, 0)), [(&root, 2)]);
    }

    #[test]
    fn removing_and_labelling_links() {
        let mut doc = Document::new();
        let a = titled(&mut doc, "A");
        let b = titled(&mut doc, "B");
        let link = doc.add_link((&a, 0), (&b, 0), "").unwrap();
        doc.set_label(link, "see also");
        assert_eq!(doc.link(link).unwrap().label, "see also");
        assert!(doc.remove_link(link).is_some());
        assert!(doc.links().is_empty());
        assert!(doc.remove_link(link).is_none());
    }

    #[test]
    fn a_link_to_a_lists_parent_covers_the_whole_list() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nPlan\n- milk\n  - [ ] oat\n- eggs\nafter");
        let other = titled(&mut doc, "Other\nbody");
        // The link ends on the parent line (1); it covers every list line.
        let link = doc.add_link((&root, 1), (&other, 0), "").unwrap();
        for line in [1, 2, 3, 4] {
            assert!(
                doc.links_at(&root, line).any(|l| l.id == link),
                "the parent's link is at line {line}"
            );
        }
        assert!(doc.links_at(&root, 5).next().is_none(), "not past the list");
        assert_eq!(doc.linked_lines(&root), vec![1], "the end stays on line 1");
        // Seen from any list line, the link is the parent's.
        assert_eq!(
            pages(&doc.connections(&root, 3)),
            [(&other, 0)],
            "the nested item shows the parent's link"
        );
    }

    #[test]
    fn a_link_to_a_list_item_covers_only_that_item() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nPlan\n- milk\n  - oat\n- eggs");
        let other = titled(&mut doc, "Other\nbody");
        let link = doc.add_link((&root, 2), (&other, 0), "").unwrap();
        assert!(doc.links_at(&root, 2).any(|l| l.id == link));
        // Its nested item, but not the parent or the sibling entry.
        assert!(doc.links_at(&root, 3).any(|l| l.id == link));
        assert!(doc.links_at(&root, 1).next().is_none());
        assert!(doc.links_at(&root, 4).next().is_none());
        assert_eq!(doc.linked_lines(&root), vec![2]);
    }

    #[test]
    fn deleting_a_page_removes_its_links() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nidea");
        let target = doc.create_linked_page(&root, 1).unwrap();
        assert!(doc.delete_page(&target));
        assert!(doc.page(&target).is_none());
        assert!(doc.links().is_empty());
        assert!(!doc.delete_page(&target));
    }

    #[test]
    fn copies_for_saving_drop_empty_pages() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nidea");
        let empty = doc.create_linked_page(&root, 1).unwrap();
        let saved = doc.without_empty_pages();
        assert!(saved.page(&empty).is_none());
        assert!(saved.links().is_empty());
        assert_eq!(doc.pages().len(), 3, "the original is untouched");
    }
    #[test]
    fn extracting_a_paragraph_moves_it_into_a_titled_new_page() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nidea\nmore");
        let key = doc.page(&root).unwrap().key(1);
        let target = doc.extract_paragraph(&root, key, false).unwrap();
        // The text moved: the new page is titled with it, the old one lost it.
        assert_eq!(doc.page(&target).unwrap().title(), "idea");
        assert_eq!(doc.page(&root).unwrap().buffer().lines(), ["Root", "more"]);
        assert!(doc.links().is_empty(), "unlinked");
        // The old page keeps its own key: nothing dangles.
        assert_eq!(
            doc.page(&root).unwrap().line_of(key),
            Some(0),
            "merged to the title"
        );
    }

    #[test]
    fn extracting_linked_keeps_the_old_key_on_the_link() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nidea\nmore");
        let key = doc.page(&root).unwrap().key(1);
        let target = doc.extract_paragraph(&root, key, true).unwrap();
        assert_eq!(doc.links().len(), 1);
        let link = &doc.links()[0];
        // One end is the new page's title, the other the removed
        // paragraph's key, which now resolves to the title line.
        assert_eq!(link.ends[1].page, target);
        assert_eq!(doc.line_of(&link.ends[1]), Some(0));
        assert_eq!(link.ends[0].page, root);
        assert_eq!(link.ends[0].key, key, "the old key is kept");
        assert_eq!(doc.line_of(&link.ends[0]), Some(0), "merged to the title");
        assert!(doc.link_between((&root, 0), (&target, 0)).is_some());
        // Seen from the new note, the source note is connected.
        assert_eq!(pages(&doc.connections(&target, 0)), [(&root, 0)]);
    }

    #[test]
    fn extracting_the_last_paragraph_leaves_a_title_only_page() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nonly");
        let key = doc.page(&root).unwrap().key(1);
        let target = doc.extract_paragraph(&root, key, false).unwrap();
        assert_eq!(doc.page(&root).unwrap().buffer().lines(), ["Root"]);
        assert!(doc.page(&root).unwrap().is_title_only());
        assert_eq!(doc.page(&target).unwrap().title(), "only");
    }

    #[test]
    fn extracting_refuses_the_title_empty_paragraphs_and_unknown_keys() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\nidea\n\nmore");
        let page = doc.page(&root).unwrap();
        let title = page.key(0);
        let empty = page.key(2);
        assert_eq!(
            doc.extract_paragraph(&root, title, false),
            None,
            "the title"
        );
        assert_eq!(doc.extract_paragraph(&root, empty, false), None, "empty");
        assert_eq!(
            doc.extract_paragraph(&root, ParagraphKey::never_issued(), false),
            None,
            "unknown key"
        );
        let other = titled(&mut doc, "Other");
        assert_eq!(
            doc.extract_paragraph(&other, title, false),
            None,
            "a key from another page"
        );
        assert_eq!(
            doc.page(&root).unwrap().buffer().lines(),
            ["Root", "idea", "", "more"],
            "nothing moved"
        );
        assert_eq!(
            doc.pages().len(),
            3,
            "no page made: the initial one, root, other"
        );
    }

    #[test]
    fn extracting_a_heading_takes_its_section_to_the_next_heading_of_its_level() {
        let mut doc = Document::new();
        let root = titled(
            &mut doc,
            "Root\nintro\n## Shop\nmilk\n### Sub\neggs\n\n## Next\nlast",
        );
        let key = doc.page(&root).unwrap().key(2);
        let target = doc.extract_paragraph(&root, key, true).unwrap();
        // The heading's text is the title; the deeper heading comes along,
        // the trailing blank line does not.
        assert_eq!(
            doc.page(&target).unwrap().buffer().lines(),
            ["Shop", "milk", "### Sub", "eggs"]
        );
        assert_eq!(
            doc.page(&root).unwrap().buffer().lines(),
            ["Root", "intro", "## Next", "last"]
        );
        assert!(doc.link_between((&root, 1), (&target, 0)).is_some());
        // One undo puts the whole section back.
        doc.page_mut(&root).unwrap().apply(EditCommand::Undo, 80);
        assert_eq!(doc.page(&root).unwrap().buffer().line_count(), 9);
    }

    #[test]
    fn a_heading_section_runs_to_the_end_without_a_heading_of_its_level() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\n# Top\n## Shop\nmilk\n#### Deep\neggs");
        let key = doc.page(&root).unwrap().key(2);
        let target = doc.extract_paragraph(&root, key, false).unwrap();
        assert_eq!(
            doc.page(&target).unwrap().buffer().lines(),
            ["Shop", "milk", "#### Deep", "eggs"]
        );
        assert_eq!(doc.page(&root).unwrap().buffer().lines(), ["Root", "# Top"]);
        assert!(doc.links().is_empty(), "unlinked");
    }

    #[test]
    fn links_to_a_sections_paragraphs_move_with_it() {
        let mut doc = Document::new();
        let root = titled(&mut doc, "Root\n## Shop\nmilk\neggs\n## Next");
        let other = titled(&mut doc, "Other\nnote");
        doc.add_link((&root, 3), (&other, 1), "eggs");
        doc.add_link((&root, 1), (&other, 0), "");
        let key = doc.page(&root).unwrap().key(1);
        let target = doc.extract_paragraph(&root, key, false).unwrap();
        // "eggs" is line 2 of the new note, and its link went with it.
        assert!(doc.link_between((&target, 2), (&other, 1)).is_some());
        // The heading's own link stays with the old place.
        assert!(doc.link_between((&root, 0), (&other, 0)).is_some());
    }

    #[test]
    fn extracting_a_log_notes_header_line_is_refused() {
        let mut doc = Document::new();
        let log = doc.create_log_page();
        let page = doc.page_mut(&log).unwrap();
        page.set_log_input("./build.log".into());
        let header_key = page.key(1);
        assert_eq!(doc.extract_paragraph(&log, header_key, false), None);
    }

    #[test]
    fn untitled_notes_are_listed_by_their_first_paragraph() {
        let mut doc = Document::new();
        let id = doc.pages()[0].id().clone();
        assert_eq!(doc.list_label(doc.page(&id).unwrap()), "Untitled");
        doc.page_mut(&id).unwrap().insert("\n\n  milk and eggs  ");
        assert_eq!(
            doc.list_label(doc.page(&id).unwrap()),
            "Untitled: milk and eggs"
        );
        let long = "a".repeat(50);
        doc.page_mut(&id).unwrap().insert(&format!("\n{long}"));
        let label = doc.list_label(doc.page(&id).unwrap());
        assert_eq!(label, "Untitled: milk and eggs", "the first with text");
        let other = doc.create_page();
        doc.page_mut(&other).unwrap().insert(&format!("\n{long}"));
        let label = doc.list_label(doc.page(&other).unwrap());
        assert_eq!(label, format!("Untitled: {}…", "a".repeat(40)));
        let titled = doc.create_page();
        doc.page_mut(&titled).unwrap().insert("Shopping\nmilk");
        assert_eq!(doc.list_label(doc.page(&titled).unwrap()), "Shopping");
    }

    #[test]
    fn untitled_log_and_file_titles_disambiguate_shared_file_names() {
        let mut doc = Document::new();
        let a = doc.create_log_page();
        let b = doc.create_log_page();
        let c = doc.create_file_page();
        for (id, input) in [
            (&a, "./one/build.log"),
            (&b, "./two/build.log"),
            (&c, "./one/todo.md"),
        ] {
            doc.page_mut(id).unwrap().set_log_input((*input).into());
        }
        assert_eq!(doc.shown_title(doc.page(&a).unwrap()), "log: one/build.log");
        assert_eq!(doc.shown_title(doc.page(&b).unwrap()), "log: two/build.log");
        assert_eq!(doc.shown_title(doc.page(&c).unwrap()), "todo.md");
    }
}
