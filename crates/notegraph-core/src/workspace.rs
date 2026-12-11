//! Which note is open: the primary editor shows the most recently opened
//! page. The workspace also remembers which pages were edited most
//! recently, for the index.

use crate::document::Document;
use crate::id::NodeId;

#[derive(Debug, Clone)]
pub struct Workspace {
    order: Vec<NodeId>,
    /// Pages edited, most recently first.
    edited: Vec<NodeId>,
}

/// How many pages the saved open and edited recency lists keep: they
/// feed the index and Ctrl+E, and a cap keeps the file's volatile lists
/// short. (`open` in memory still lists every page; only the saved list
/// is capped.)
pub const MAX_RECENT: usize = 10;

impl Workspace {
    /// A workspace listing every page of `document`, opened in `order`
    /// first (unknown ids are skipped), then in document order, and
    /// remembering `edited` (most recent first).
    pub fn new(document: &Document, order: &[NodeId], edited: &[NodeId]) -> Self {
        let mut workspace = Self {
            order: order.to_vec(),
            edited: edited.to_vec(),
        };
        workspace.sync(document);
        workspace
    }

    /// Opens `page` in the primary editor; the page it replaces goes to the
    /// top of the index.
    pub fn open(&mut self, page: &NodeId) {
        self.order.retain(|id| id != page);
        self.order.insert(0, page.clone());
    }

    /// Records an edit to `page`.
    pub fn touch(&mut self, page: &NodeId) {
        if self.edited.first() != Some(page) {
            self.edited.retain(|id| id != page);
            self.edited.insert(0, page.clone());
            self.edited.truncate(MAX_RECENT);
        }
    }

    /// Pages edited, most recently first.
    pub fn edited(&self) -> &[NodeId] {
        &self.edited
    }

    /// Every page: the edited ones, most recent first, then the rest in
    /// the order they were opened.
    pub fn recent(&self) -> Vec<NodeId> {
        let rest = self.order.iter().filter(|id| !self.edited.contains(id));
        self.edited.iter().chain(rest).cloned().collect()
    }

    /// Drops pages that no longer exist and appends pages never opened.
    pub fn sync(&mut self, document: &Document) {
        self.edited.retain(|id| document.page(id).is_some());
        self.order.retain(|id| document.page(id).is_some());
        self.edited.truncate(MAX_RECENT);
        let mut seen: Vec<NodeId> = Vec::with_capacity(self.order.len());
        self.order.retain(|id| {
            let fresh = !seen.contains(id);
            seen.push(id.clone());
            fresh
        });
        for page in document.pages() {
            if !self.order.contains(page.id()) {
                self.order.push(page.id().clone());
            }
        }
    }

    /// Every page, most recently opened first.
    pub fn order(&self) -> &[NodeId] {
        &self.order
    }

    /// Every page with its shown title, in the index's order (see
    /// [`Self::recent`]): the index switcher lists these, built when it
    /// opens.
    pub fn index(&self, document: &Document) -> Vec<(NodeId, String)> {
        self.recent()
            .into_iter()
            .filter_map(|id| {
                let page = document.page(&id)?;
                Some((id, document.shown_title(page).into_owned()))
            })
            .collect()
    }

    /// The page in the primary editor.
    pub fn primary(&self) -> Option<&NodeId> {
        self.order.first()
    }

    /// The note a quick switch to "the last note" goes to: the first page
    /// besides the primary in the index's order (most recently edited,
    /// then most recently opened).
    pub fn last(&self) -> Option<&NodeId> {
        let primary = self.primary()?;
        self.edited
            .iter()
            .chain(&self.order)
            .find(|id| *id != primary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document_with(n: usize) -> (Document, Vec<NodeId>) {
        let mut doc = Document::new();
        for _ in 1..n {
            doc.create_page();
        }
        let ids = doc.pages().iter().map(|p| p.id().clone()).collect();
        (doc, ids)
    }

    #[test]
    fn single_page_is_primary_with_an_empty_index() {
        let (doc, ids) = document_with(1);
        let ws = Workspace::new(&doc, &[], &[]);
        assert_eq!(ws.primary(), Some(&ids[0]));
        assert_eq!(ws.recent(), ids);
    }

    #[test]
    fn the_edited_list_is_capped() {
        let (doc, ids) = document_with(15);
        let mut ws = Workspace::new(&doc, &[], &[]);
        for id in &ids {
            ws.touch(id);
        }
        assert_eq!(ws.edited().len(), MAX_RECENT);
        assert_eq!(ws.edited()[0], ids[14], "most recent first");
    }

    #[test]
    fn opening_moves_the_previous_primary_to_the_top_of_the_index() {
        let (doc, ids) = document_with(3);
        let mut ws = Workspace::new(&doc, &[], &[]);
        ws.open(&ids[2]);
        assert_eq!(ws.primary(), Some(&ids[2]));
        assert_eq!(ws.order(), [ids[2].clone(), ids[0].clone(), ids[1].clone()]);
    }

    #[test]
    fn deleted_pages_leave_on_sync() {
        let (mut doc, ids) = document_with(3);
        let mut ws = Workspace::new(&doc, &[], &[]);
        doc.delete_page(&ids[0]);
        ws.sync(&doc);
        assert_eq!(ws.order(), [ids[1].clone(), ids[2].clone()]);
    }

    #[test]
    fn saved_order_is_restored_and_cleaned() {
        let (doc, ids) = document_with(3);
        let saved = [ids[2].clone(), NodeId::from("gone"), ids[2].clone()];
        let ws = Workspace::new(&doc, &saved, &[]);
        assert_eq!(ws.order(), [ids[2].clone(), ids[0].clone(), ids[1].clone()]);
    }

    #[test]
    fn the_index_lists_every_page_with_its_title_in_recent_order() {
        let (mut doc, ids) = document_with(3);
        let page = doc.page_mut(&ids[1]).unwrap();
        page.apply(crate::EditCommand::Insert("Middle note".into()), 80);
        let mut ws = Workspace::new(&doc, &[], &[ids[2].clone()]);
        ws.touch(&ids[1]);
        let index = ws.index(&doc);
        assert_eq!(
            index.iter().map(|(id, _)| id).collect::<Vec<_>>(),
            [&ids[1], &ids[2], &ids[0]],
            "edited most recent first, then the rest in opened order"
        );
        assert_eq!(index[0].1, "Middle note");
        assert_eq!(index[1].1, "", "untitled pages have an empty title");
        // A deleted page leaves the index on sync.
        doc.delete_page(&ids[2]);
        ws.sync(&doc);
        assert_eq!(
            ws.index(&doc).iter().map(|(id, _)| id).collect::<Vec<_>>(),
            [&ids[1], &ids[0]]
        );
    }

    #[test]
    fn last_is_the_most_recent_page_besides_the_primary() {
        // Only one page: there is no last note.
        let (doc, ids) = document_with(1);
        let ws = Workspace::new(&doc, &[], &[]);
        assert_eq!(ws.last(), None);
        drop((doc, ids));
        let (mut doc, ids) = document_with(3);
        let mut ws = Workspace::new(&doc, &[], &[]);
        // The primary's replacement is the last opened before it.
        ws.open(&ids[2]);
        assert_eq!(ws.last(), Some(&ids[0]));
        // An edit to another page makes that the last note instead.
        ws.touch(&ids[1]);
        assert_eq!(ws.last(), Some(&ids[1]));
        // A deleted page is skipped.
        doc.delete_page(&ids[1]);
        ws.sync(&doc);
        assert_eq!(ws.last(), Some(&ids[0]));
    }

    #[test]
    fn recent_lists_edited_pages_first() {
        let (mut doc, ids) = document_with(3);
        let mut ws = Workspace::new(&doc, &[], &[ids[1].clone()]);
        ws.touch(&ids[2]);
        ws.touch(&ids[1]);
        ws.touch(&ids[1]);
        assert_eq!(ws.edited(), [ids[1].clone(), ids[2].clone()]);
        assert_eq!(
            ws.recent(),
            [ids[1].clone(), ids[2].clone(), ids[0].clone()]
        );
        doc.delete_page(&ids[2]);
        ws.sync(&doc);
        assert_eq!(ws.edited(), [ids[1].clone()]);
    }
}
