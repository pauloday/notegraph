//! Which pages are open where: the two editor panels and the index.
//!
//! Pages are kept in most-recently-opened order. The first is shown in the
//! left editor, the second in the right editor, and the rest are listed in
//! the index. Only opening or creating a page reorders them; moving focus
//! between the editors does not.

use crate::document::Document;
use crate::id::NodeId;

/// One of the two editor panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Left,
    Right,
}

#[derive(Debug, Clone)]
pub struct Workspace {
    order: Vec<NodeId>,
    focus: Panel,
}

impl Workspace {
    /// A workspace listing every page of `document`, opened in `order`
    /// first (unknown ids are skipped), then in document order.
    pub fn new(document: &Document, order: &[NodeId]) -> Self {
        let mut workspace = Self {
            order: order.to_vec(),
            focus: Panel::Left,
        };
        workspace.sync(document);
        workspace
    }

    /// Opens `page` in the left editor. When it was opened from page
    /// `from` (by following a link), `from` moves to the right editor;
    /// otherwise everything else shifts one place right.
    pub fn open(&mut self, page: &NodeId, from: Option<&NodeId>) {
        if let Some(from) = from.filter(|f| *f != page) {
            self.order.retain(|id| id != from);
            self.order.insert(0, from.clone());
        }
        self.order.retain(|id| id != page);
        self.order.insert(0, page.clone());
        self.focus = Panel::Left;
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
        if self.page_in(self.focus).is_none() {
            self.focus = Panel::Left;
        }
    }

    pub fn order(&self) -> &[NodeId] {
        &self.order
    }

    /// The page shown in `panel`, if that panel is in use.
    pub fn page_in(&self, panel: Panel) -> Option<&NodeId> {
        match panel {
            Panel::Left => self.order.first(),
            Panel::Right => self.order.get(1),
        }
    }

    /// Pages listed in the index, most recently opened first.
    pub fn index(&self) -> &[NodeId] {
        self.order.get(2..).unwrap_or(&[])
    }

    pub fn focus(&self) -> Panel {
        self.focus
    }

    /// The page in the focused editor.
    pub fn focused_page(&self) -> Option<&NodeId> {
        self.page_in(self.focus)
    }

    /// Moves keyboard focus to `panel` if it shows a page. Pages keep
    /// their positions.
    pub fn set_focus(&mut self, panel: Panel) {
        if self.page_in(panel).is_some() {
            self.focus = panel;
        }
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
    fn single_page_fills_the_left_editor() {
        let (doc, ids) = document_with(1);
        let ws = Workspace::new(&doc, &[]);
        assert_eq!(ws.page_in(Panel::Left), Some(&ids[0]));
        assert_eq!(ws.page_in(Panel::Right), None);
        assert!(ws.index().is_empty());
    }

    #[test]
    fn following_a_link_shifts_the_source_right() {
        let (doc, ids) = document_with(3);
        let mut ws = Workspace::new(&doc, &[]);
        // [0, 1, 2]: page 1 is on the right. Following a link from it to 2:
        ws.set_focus(Panel::Right);
        ws.open(&ids[2], Some(&ids[1]));
        assert_eq!(ws.order(), [ids[2].clone(), ids[1].clone(), ids[0].clone()]);
        assert_eq!(ws.focus(), Panel::Left);
        assert_eq!(ws.index(), [ids[0].clone()]);
    }

    #[test]
    fn opening_from_the_index_shifts_everything_right() {
        let (doc, ids) = document_with(4);
        let mut ws = Workspace::new(&doc, &[]);
        ws.open(&ids[3], None);
        assert_eq!(
            ws.order(),
            [
                ids[3].clone(),
                ids[0].clone(),
                ids[1].clone(),
                ids[2].clone()
            ]
        );
    }

    #[test]
    fn focus_switches_without_moving_pages() {
        let (doc, ids) = document_with(2);
        let mut ws = Workspace::new(&doc, &[]);
        ws.set_focus(Panel::Right);
        assert_eq!(ws.focused_page(), Some(&ids[1]));
        assert_eq!(ws.order(), ids);
    }

    #[test]
    fn focus_requires_a_page_in_the_panel() {
        let (doc, _) = document_with(1);
        let mut ws = Workspace::new(&doc, &[]);
        ws.set_focus(Panel::Right);
        assert_eq!(ws.focus(), Panel::Left);
    }

    #[test]
    fn saved_order_is_restored_and_cleaned() {
        let (doc, ids) = document_with(3);
        let saved = [ids[2].clone(), NodeId::from("gone"), ids[2].clone()];
        let ws = Workspace::new(&doc, &saved);
        assert_eq!(ws.order(), [ids[2].clone(), ids[0].clone(), ids[1].clone()]);
    }
}
