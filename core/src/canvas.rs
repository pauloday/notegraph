//! JSON Canvas 1.0 (https://jsoncanvas.org/spec/1.0/) serialization with
//! notegraph extensions on text nodes: `title`, `subjects`, `paragraphLinks`.

use serde::{Deserialize, Serialize};

use crate::model::{Document, Edge, Node, ParagraphLink};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Canvas {
    pub nodes: Vec<CanvasNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<CanvasEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasNode {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    // notegraph extensions:
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subjects: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paragraph_links: Vec<CanvasParagraphLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasParagraphLink {
    pub paragraph: usize,
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasEdge {
    pub id: String,
    pub from_node: String,
    pub to_node: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_side: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_side: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl Document {
    pub fn to_canvas(&self) -> Canvas {
        Canvas {
            nodes: self.nodes.iter().map(node_to_canvas).collect(),
            edges: self.edges.iter().map(edge_to_canvas).collect(),
        }
    }

    pub fn from_canvas(canvas: &Canvas) -> Document {
        Document {
            nodes: canvas.nodes.iter().map(node_from_canvas).collect(),
            edges: canvas.edges.iter().map(edge_from_canvas).collect(),
        }
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(&self.to_canvas())
    }

    pub fn from_json(json: &str) -> serde_json::Result<Document> {
        let canvas: Canvas = serde_json::from_str(json)?;
        Ok(Document::from_canvas(&canvas))
    }
}

fn node_to_canvas(n: &Node) -> CanvasNode {
    CanvasNode {
        id: n.id.clone(),
        node_type: "text".to_string(),
        x: n.x,
        y: n.y,
        width: n.width,
        height: n.height,
        text: if n.text.is_empty() { None } else { Some(n.text.clone()) },
        color: None,
        title: if n.title.is_empty() { None } else { Some(n.title.clone()) },
        subjects: n.subjects.clone(),
        paragraph_links: n
            .paragraph_links
            .iter()
            .map(|p| CanvasParagraphLink { paragraph: p.paragraph, target: p.target.clone() })
            .collect(),
    }
}

fn node_from_canvas(n: &CanvasNode) -> Node {
    Node {
        id: n.id.clone(),
        title: n.title.clone().unwrap_or_default(),
        text: n.text.clone().unwrap_or_default(),
        subjects: n.subjects.clone(),
        paragraph_links: n
            .paragraph_links
            .iter()
            .map(|p| ParagraphLink { paragraph: p.paragraph, target: p.target.clone() })
            .collect(),
        x: n.x,
        y: n.y,
        width: n.width,
        height: n.height,
    }
}

fn edge_to_canvas(e: &Edge) -> CanvasEdge {
    CanvasEdge {
        id: e.id.clone(),
        from_node: e.from_node.clone(),
        to_node: e.to_node.clone(),
        from_side: e.from_side.clone(),
        to_side: e.to_side.clone(),
        label: e.label.clone(),
        color: e.color.clone(),
    }
}

fn edge_from_canvas(e: &CanvasEdge) -> Edge {
    Edge {
        id: e.id.clone(),
        from_node: e.from_node.clone(),
        to_node: e.to_node.clone(),
        from_side: e.from_side.clone(),
        to_side: e.to_side.clone(),
        label: e.label.clone(),
        color: e.color.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_preserves_extensions() {
        let mut doc = Document::new();
        let mut n = Node::new("n1");
        n.title = "Hello".into();
        n.text = "first\nsecond".into();
        n.subjects = vec!["rust".to_string()];
        n.paragraph_links = vec![ParagraphLink { paragraph: 1, target: "n2".into() }];
        n.x = 10.0;
        n.y = 20.0;
        n.width = 300.0;
        n.height = 100.0;
        doc.add_node(n);
        doc.edges.push(Edge {
            id: "e1".into(),
            from_node: "n1".into(),
            to_node: "n2".into(),
            from_side: Some("right".into()),
            to_side: Some("left".into()),
            label: None,
            color: None,
        });

        let json = doc.to_json().unwrap();
        let back = Document::from_json(&json).unwrap();
        assert_eq!(doc, back);
        assert!(json.contains("\"type\": \"text\""));
        assert!(json.contains("\"paragraph_links\""));
    }

    #[test]
    fn parses_plain_json_canvas() {
        let json = r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":100,"height":50,"text":"hi"}],"edges":[]}"#;
        let doc = Document::from_json(json).unwrap();
        assert_eq!(doc.nodes.len(), 1);
        assert_eq!(doc.nodes[0].text, "hi");
        assert!(doc.nodes[0].subjects.is_empty());
    }
}
