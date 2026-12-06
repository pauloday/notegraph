//! Which note is open: the primary editor shows the most recently opened
//! page, and the index lists the others, most recent first. Only opening a
//! page reorders them.

use crate::document::Document;
use crate::id::NodeId;

#[derive(Debug, Clone)]
pub struct Workspace {
    order: Vec<NodeId>,
}

impl Workspace {
    /// A workspace listing every page of `document`, opened in `order`
    /// first (unknown ids are skipped), then in document order.
    pub fn new(document: &Document, order: &[NodeId]) -> Self {
        let mut workspace = Self {
            order: order.to_vec(),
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

    /// Drops pages that no longer exist and appends pages never opened.
    pub fn sync(&mut self, document: &Document) {
        self.order.retain(|id| document.page(id).is_some());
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

    /// The page in the primary editor.
    pub fn primary(&self) -> Option<&NodeId> {
        self.order.first()
    }

    /// Pages listed in the index, most recently opened first.
    pub fn index(&self) -> &[NodeId] {
        self.order.get(1..).unwrap_or(&[])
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
        let ws = Workspace::new(&doc, &[]);
        assert_eq!(ws.primary(), Some(&ids[0]));
        assert!(ws.index().is_empty());
    }

    #[test]
    fn opening_moves_the_previous_primary_to_the_top_of_the_index() {
        let (doc, ids) = document_with(3);
        let mut ws = Workspace::new(&doc, &[]);
        ws.open(&ids[2]);
        assert_eq!(ws.primary(), Some(&ids[2]));
        assert_eq!(ws.index(), [ids[0].clone(), ids[1].clone()]);
    }

    #[test]
    fn deleted_pages_leave_on_sync() {
        let (mut doc, ids) = document_with(3);
        let mut ws = Workspace::new(&doc, &[]);
        doc.delete_page(&ids[0]);
        ws.sync(&doc);
        assert_eq!(ws.order(), [ids[1].clone(), ids[2].clone()]);
    }

    #[test]
    fn saved_order_is_restored_and_cleaned() {
        let (doc, ids) = document_with(3);
        let saved = [ids[2].clone(), NodeId::from("gone"), ids[2].clone()];
        let ws = Workspace::new(&doc, &saved);
        assert_eq!(ws.order(), [ids[2].clone(), ids[0].clone(), ids[1].clone()]);
    }
}
