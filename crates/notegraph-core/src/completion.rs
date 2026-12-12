//! Title completion: while a note's title is typed, the titles of other
//! notes that hold what is typed, so typing a tag can reach the note
//! that already has it. Titles are unique within a file (see
//! [`Document::page_titled`]), so choosing one and pressing Enter opens
//! that note instead of making a second one.

use crate::document::Document;
use crate::id::NodeId;

/// How many titles are offered at once.
pub const MAX_OPTIONS: usize = 8;

/// The titles offered for the title being typed in one note, and which
/// one the user has chosen with the arrow keys, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleCompletion {
    /// The note whose title is being typed.
    page: NodeId,
    /// The title the options were found for.
    typed: String,
    /// Other notes' titles holding `typed`, best first.
    options: Vec<String>,
    /// The option chosen by hand; none until an arrow key moves to one.
    selected: Option<usize>,
    /// Hidden (Esc) until the title changes.
    dismissed: bool,
}

impl TitleCompletion {
    /// The completion for `page`'s title as it is now: `previous` kept
    /// (its choice included) while it is for the same note and title,
    /// else found afresh with nothing chosen. `None` for an untitled
    /// note.
    pub fn refresh(previous: Option<Self>, document: &Document, page: &NodeId) -> Option<Self> {
        let typed = document.page(page)?.title().trim();
        if typed.is_empty() {
            return None;
        }
        if let Some(previous) = previous.filter(|p| p.page == *page && p.typed == typed) {
            return Some(previous);
        }
        let options = document
            .titles_holding(typed, page)
            .into_iter()
            .take(MAX_OPTIONS)
            .map(str::to_owned)
            .collect();
        Some(Self {
            page: page.clone(),
            typed: typed.to_owned(),
            options,
            selected: None,
            dismissed: false,
        })
    }

    /// The titles shown, best first: none while dismissed.
    pub fn shown(&self) -> &[String] {
        if self.dismissed {
            &[]
        } else {
            &self.options
        }
    }

    /// Whether any title is shown.
    pub fn is_shown(&self) -> bool {
        !self.shown().is_empty()
    }

    /// The option chosen by hand, if any.
    pub fn selected(&self) -> Option<usize> {
        self.selected.filter(|_| self.is_shown())
    }

    /// Down: chooses the next option (the first, if none is chosen),
    /// stopping at the last.
    pub fn down(&mut self) {
        let last = self.shown().len().saturating_sub(1);
        self.selected = Some(self.selected.map_or(0, |i| (i + 1).min(last)));
    }

    /// Up: chooses the option before, or from the first, none. Returns
    /// false when none was chosen, so the key can do what it usually
    /// does.
    pub fn up(&mut self) -> bool {
        match self.selected {
            None => false,
            Some(0) => {
                self.selected = None;
                true
            }
            Some(i) => {
                self.selected = Some(i - 1);
                true
            }
        }
    }

    /// Chooses option `index` (a click on it).
    pub fn select(&mut self, index: usize) {
        if index < self.shown().len() {
            self.selected = Some(index);
        }
    }

    /// What Tab fills in: the chosen option, else the first.
    pub fn completion(&self) -> Option<&str> {
        let shown = self.shown();
        shown
            .get(self.selected.unwrap_or(0))
            .or(shown.first())
            .map(String::as_str)
    }

    /// What Enter fills in: the option chosen by hand, if any. Without
    /// one, Enter ignores the completion.
    pub fn chosen(&self) -> Option<&str> {
        self.selected()
            .and_then(|i| self.shown().get(i))
            .map(String::as_str)
    }

    /// Hides the options until the title changes.
    pub fn dismiss(&mut self) {
        self.dismissed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(titles: &[&str]) -> (Document, Vec<NodeId>) {
        let mut doc = Document::new();
        let mut ids = vec![doc.pages()[0].id().clone()];
        for _ in 1..titles.len() {
            ids.push(doc.create_page());
        }
        for (id, title) in ids.iter().zip(titles) {
            doc.page_mut(id).unwrap().insert(title);
        }
        (doc, ids)
    }

    fn shown(c: &TitleCompletion) -> Vec<&str> {
        c.shown().iter().map(String::as_str).collect()
    }

    #[test]
    fn offers_other_titles_holding_the_typed_text_in_any_case() {
        let (doc, ids) = document(&["ta", "Rust tags", "Tasks", "beta", "other", "TA"]);
        let c = TitleCompletion::refresh(None, &doc, &ids[0]).unwrap();
        assert_eq!(
            shown(&c),
            ["TA", "Tasks", "Rust tags", "beta"],
            "the same title, then titles starting with it, then the rest"
        );
        let (doc, ids) = document(&["", "Rust"]);
        assert_eq!(TitleCompletion::refresh(None, &doc, &ids[0]), None);
    }

    #[test]
    fn arrows_choose_and_enter_takes_only_a_chosen_option() {
        let (doc, ids) = document(&["x", "one x", "two x", "three x"]);
        let mut c = TitleCompletion::refresh(None, &doc, &ids[0]).unwrap();
        assert_eq!(c.chosen(), None, "Enter ignores an untouched list");
        assert_eq!(c.completion(), Some("one x"), "Tab fills the first");
        assert!(!c.up(), "Up with nothing chosen passes on");
        c.down();
        c.down();
        assert_eq!(c.chosen(), Some("two x"));
        assert_eq!(c.completion(), Some("two x"));
        c.down();
        c.down();
        assert_eq!(c.selected(), Some(2), "stops at the last");
        assert!(c.up());
        assert!(c.up());
        assert!(c.up());
        assert_eq!(c.selected(), None, "Up from the first chooses none");
        c.select(1);
        assert_eq!(c.chosen(), Some("two x"));
    }

    #[test]
    fn the_choice_lasts_until_the_title_changes() {
        let (mut doc, ids) = document(&["t", "one t", "two t"]);
        let mut c = TitleCompletion::refresh(None, &doc, &ids[0]).unwrap();
        c.down();
        let c = TitleCompletion::refresh(Some(c), &doc, &ids[0]).unwrap();
        assert_eq!(c.selected(), Some(0));
        doc.page_mut(&ids[0]).unwrap().insert("w");
        let mut c = TitleCompletion::refresh(Some(c), &doc, &ids[0]).unwrap();
        assert_eq!(shown(&c), ["two t"]);
        assert_eq!(c.selected(), None);
        c.dismiss();
        assert!(!c.is_shown());
        assert_eq!(c.completion(), None);
        let c = TitleCompletion::refresh(Some(c), &doc, &ids[0]).unwrap();
        assert!(!c.is_shown(), "dismissed until the title changes");
    }
}
