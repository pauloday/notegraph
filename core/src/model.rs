//! Document model: pages (text nodes), paragraphs, paragraph-to-page links,
//! and subjects (tag-like strings that match other pages' titles).

/// A whole notegraph document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

/// A page. The first paragraph of `text` is the page title.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: String,
    pub title: String,
    /// Body text; paragraphs are separated by single newlines.
    pub text: String,
    /// Tag-like strings; a subject matches a page when it equals that page's title.
    pub subjects: Vec<String>,
    /// Directional links: (paragraph index within `text`, target node id).
    pub paragraph_links: Vec<ParagraphLink>,
    /// JSON Canvas geometry, assigned by the automatic layout algorithm.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphLink {
    pub paragraph: usize,
    pub target: String,
}

/// A JSON Canvas edge between two nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub id: String,
    pub from_node: String,
    pub to_node: String,
    pub from_side: Option<String>,
    pub to_side: Option<String>,
    pub label: Option<String>,
    pub color: Option<String>,
}

impl Document {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(&mut self, node: Node) -> &Node {
        self.nodes.push(node);
        self.nodes.last().expect("just pushed")
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    /// A page's paragraphs: the title first, then each newline-separated body line.
    pub fn paragraphs(node: &Node) -> Vec<&str> {
        let mut out = Vec::new();
        if !node.title.is_empty() {
            out.push(node.title.as_str());
        }
        out.extend(node.text.split('\n'));
        out
    }

    /// Pages whose title equals `subject`, i.e. the pages a subject links to.
    pub fn pages_for_subject(&self, subject: &str) -> Vec<&Node> {
        self.nodes.iter().filter(|n| n.title == subject).collect()
    }
}

impl Node {
    pub fn new(id: impl Into<String>) -> Self {
        Node {
            id: id.into(),
            title: String::new(),
            text: String::new(),
            subjects: Vec::new(),
            paragraph_links: Vec::new(),
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_put_title_first() {
        let mut n = Node::new("a");
        n.title = "Title".into();
        n.text = "one\ntwo".into();
        assert_eq!(Document::paragraphs(&n), vec!["Title", "one", "two"]);
    }

    #[test]
    fn subject_matches_page_by_title() {
        let mut doc = Document::new();
        let mut tag = Node::new("tag");
        tag.title = "rust".into();
        let mut page = Node::new("p");
        page.title = "Notes".into();
        page.subjects = vec!["rust".to_string(), "linux".to_string()];
        doc.add_node(tag);
        doc.add_node(page);
        let hits = doc.pages_for_subject("rust");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "tag");
        assert!(doc.pages_for_subject("linux").is_empty());
    }
}
