//! The whole note graph: pages, paragraph→page links and subjects.

use crate::id::NodeId;
use crate::page::Page;

/// All pages of one file, in creation order.
#[derive(Debug, Clone)]
pub struct Document {
    pages: Vec<Page>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// A document with one empty page, like a fresh notepad.
    pub fn new() -> Self {
        Self {
            pages: vec![Page::new(NodeId::generate())],
        }
    }

    /// A document holding `pages`; an empty list gets one empty page.
    pub fn from_pages(pages: Vec<Page>) -> Self {
        if pages.is_empty() {
            Self::new()
        } else {
            Self { pages }
        }
    }

    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    pub fn page(&self, id: &NodeId) -> Option<&Page> {
        self.pages.iter().find(|p| p.id() == id)
    }

    pub fn page_mut(&mut self, id: &NodeId) -> Option<&mut Page> {
        self.pages.iter_mut().find(|p| p.id() == id)
    }

    /// Adds an empty page and returns its id.
    pub fn create_page(&mut self) -> NodeId {
        let id = NodeId::generate();
        self.pages.push(Page::new(id.clone()));
        id
    }

    /// The page paragraph `line` of page `from` links to, creating an empty
    /// page and the link if there is none yet (or its target is gone).
    /// Returns `None` for the title line or an unknown page.
    pub fn follow_or_create_link(&mut self, from: &NodeId, line: usize) -> Option<NodeId> {
        let page = self.page(from)?;
        if line == 0 || line >= page.buffer().line_count() {
            return None;
        }
        if let Some(target) = page.link(line).filter(|t| self.page(t).is_some()) {
            return Some(target.clone());
        }
        let target = self.create_page();
        self.page_mut(from)?.set_link(line, Some(target.clone()));
        Some(target)
    }

    /// The page whose title is `subject`, which makes it the subject's page.
    pub fn subject_page(&self, subject: &str) -> Option<&Page> {
        let subject = subject.trim();
        self.pages.iter().find(|p| p.title().trim() == subject)
    }

    /// The id of `subject`'s page, creating a page titled `subject` if no
    /// page has that title yet.
    pub fn subject_page_or_create(&mut self, subject: &str) -> NodeId {
        if let Some(page) = self.subject_page(subject) {
            return page.id().clone();
        }
        let id = self.create_page();
        if let Some(page) = self.page_mut(&id) {
            page.insert(subject.trim());
        }
        id
    }

    /// Every subject used on any page, sorted case-insensitively.
    pub fn all_subjects(&self) -> Vec<String> {
        let mut subjects: Vec<String> = self
            .pages
            .iter()
            .flat_map(|p| p.subjects().iter().cloned())
            .collect();
        subjects.sort_by_key(|s| s.to_lowercase());
        subjects.dedup();
        subjects
    }

    /// Deletes page `id` and every link to it. Returns whether it existed.
    pub fn delete_page(&mut self, id: &NodeId) -> bool {
        let before = self.pages.len();
        self.pages.retain(|p| p.id() != id);
        if self.pages.len() == before {
            return false;
        }
        for page in &mut self.pages {
            for line in 1..page.buffer().line_count() {
                if page.link(line) == Some(id) {
                    page.set_link(line, None);
                }
            }
        }
        true
    }

    /// The paragraphs that link to `target`, as (page, line) pairs in
    /// document order. Empty paragraphs are left out: there is nothing to
    /// show for them.
    pub fn linking_paragraphs(&self, target: &NodeId) -> Vec<(NodeId, usize)> {
        let mut found = Vec::new();
        for page in &self.pages {
            for line in 1..page.buffer().line_count() {
                if page.link(line) == Some(target) && !page.buffer().line(line).trim().is_empty() {
                    found.push((page.id().clone(), line));
                }
            }
        }
        found
    }

    /// A copy without empty pages (see [`Page::is_empty`]) or links to
    /// them; possibly with no pages at all. Used when saving, so empty
    /// notes are never written.
    pub(crate) fn without_empty_pages(&self) -> Document {
        let mut copy = self.clone();
        let empty: Vec<NodeId> = self
            .pages
            .iter()
            .filter(|p| p.is_empty())
            .map(|p| p.id().clone())
            .collect();
        for id in &empty {
            copy.delete_page(id);
        }
        copy
    }

    /// Pages tagged with `subject`.
    pub fn pages_with_subject<'a>(&'a self, subject: &'a str) -> impl Iterator<Item = &'a Page> {
        self.pages
            .iter()
            .filter(move |p| p.subjects().iter().any(|s| s == subject))
    }

    /// Pages that link to `target` from one of their paragraphs.
    pub fn backlinks<'a>(&'a self, target: &'a NodeId) -> impl Iterator<Item = &'a Page> {
        self.pages
            .iter()
            .filter(move |p| p.paragraphs().any(|(_, link)| link == Some(target)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cursor, EditCommand};

    fn titled(doc: &mut Document, title: &str) -> NodeId {
        let id = doc.create_page();
        doc.page_mut(&id).unwrap().insert(title);
        id
    }

    #[test]
    fn new_document_has_one_empty_page() {
        let doc = Document::new();
        assert_eq!(doc.pages().len(), 1);
        assert_eq!(doc.pages()[0].title(), "");
        assert_eq!(Document::from_pages(vec![]).pages().len(), 1);
    }

    #[test]
    fn following_a_paragraph_creates_then_reuses_its_page() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        let page = doc.page_mut(&root).unwrap();
        page.insert("Root\nfirst thought");

        let target = doc.follow_or_create_link(&root, 1).unwrap();
        assert_eq!(doc.pages().len(), 2);
        assert_eq!(doc.page(&root).unwrap().link(1), Some(&target));
        assert_eq!(doc.follow_or_create_link(&root, 1), Some(target.clone()));
        assert_eq!(doc.pages().len(), 2);
        assert_eq!(doc.backlinks(&target).count(), 1);
    }

    #[test]
    fn title_and_missing_lines_do_not_link() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        assert_eq!(doc.follow_or_create_link(&root, 0), None);
        assert_eq!(doc.follow_or_create_link(&root, 5), None);
        assert_eq!(doc.follow_or_create_link(&NodeId::from("nope"), 1), None);
    }

    #[test]
    fn dangling_link_is_replaced_with_a_new_page() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        let page = doc.page_mut(&root).unwrap();
        page.insert("Root\nidea");
        page.set_link(1, Some(NodeId::from("gone")));
        let target = doc.follow_or_create_link(&root, 1).unwrap();
        assert_ne!(target, NodeId::from("gone"));
    }

    #[test]
    fn subjects_resolve_to_the_page_with_that_title() {
        let mut doc = Document::new();
        let a = titled(&mut doc, "Rust");
        let b = titled(&mut doc, "Notes on borrowing");
        doc.page_mut(&b).unwrap().add_subject("Rust");

        assert_eq!(doc.subject_page("Rust").map(|p| p.id()), Some(&a));
        assert_eq!(doc.subject_page("Go").map(|p| p.id()), None);
        let tagged: Vec<_> = doc.pages_with_subject("Rust").map(|p| p.id()).collect();
        assert_eq!(tagged, [&b]);
    }

    #[test]
    fn subject_page_is_found_or_created_once() {
        let mut doc = Document::new();
        let rust = titled(&mut doc, "Rust");
        assert_eq!(doc.subject_page_or_create("Rust"), rust);
        let go = doc.subject_page_or_create(" Go ");
        assert_eq!(doc.page(&go).unwrap().title(), "Go");
        assert_eq!(doc.subject_page_or_create("Go"), go);
        assert_eq!(doc.pages().len(), 3);
    }

    #[test]
    fn links_survive_editing_around_them() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\nidea");
        let target = doc.follow_or_create_link(&root, 1).unwrap();

        let page = doc.page_mut(&root).unwrap();
        page.set_cursor(Cursor { line: 1, col: 0 });
        page.apply(EditCommand::Newline, 90);
        assert_eq!(page.link(2), Some(&target));
    }

    #[test]
    fn all_subjects_are_sorted_and_unique() {
        let mut doc = Document::new();
        let a = doc.pages()[0].id().clone();
        let b = doc.create_page();
        doc.page_mut(&a).unwrap().add_subject("rust");
        doc.page_mut(&a).unwrap().add_subject("Notes");
        doc.page_mut(&b).unwrap().add_subject("rust");
        assert_eq!(doc.all_subjects(), ["Notes", "rust"]);
    }

    #[test]
    fn deleting_a_page_removes_links_to_it() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\nidea");
        let target = doc.follow_or_create_link(&root, 1).unwrap();
        assert_eq!(doc.linking_paragraphs(&target), [(root.clone(), 1)]);
        assert!(doc.delete_page(&target));
        assert!(doc.page(&target).is_none());
        assert_eq!(doc.page(&root).unwrap().link(1), None);
        assert!(!doc.delete_page(&target));
    }

    #[test]
    fn empty_paragraphs_are_not_listed_as_links() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\nidea");
        let target = doc.follow_or_create_link(&root, 1).unwrap();
        let page = doc.page_mut(&root).unwrap();
        page.set_cursor(crate::Cursor { line: 1, col: 4 });
        for _ in 0..4 {
            page.apply(EditCommand::Backspace, 90);
        }
        assert!(doc.linking_paragraphs(&target).is_empty());
    }

    #[test]
    fn copies_for_saving_drop_empty_pages() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\nidea");
        let empty = doc.follow_or_create_link(&root, 1).unwrap();
        let saved = doc.without_empty_pages();
        assert!(saved.page(&empty).is_none());
        assert_eq!(saved.page(&root).unwrap().link(1), None);
        assert_eq!(doc.pages().len(), 2, "the original is untouched");
    }
}
