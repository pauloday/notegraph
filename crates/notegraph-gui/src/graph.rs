//! The canvas view (experimental): every note drawn at its place on the
//! 2D canvas, as other JSON Canvas viewers show the file.
//!
//! Notes are placed by the core's [`layout`], the same positions the file
//! is saved with, one canvas unit to a logical pixel; each is drawn like
//! the editor draws it, markdown and tables included. The view pans with
//! the wheel and by dragging; the `#` button (or Esc) leaves it.

use notegraph_core::jsoncanvas::layout;
use notegraph_core::NodeId;

use crate::canvas::Canvas;
use crate::editor::TextArea;
use crate::view::{border_width, draw_page, page_layout, Fonts, Rect, Scene, PADDING};

/// Space between a note's frame and its text, in logical pixels.
const NODE_PAD: f32 = 12.0;

/// A note as the canvas view draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub page: NodeId,
    /// The note's frame on screen.
    pub rect: Rect,
}

/// Where the canvas view is looking.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraphView {
    /// Screen position of the canvas origin, in physical pixels.
    pub origin: (f32, f32),
}

impl GraphView {
    /// A view centred on the main note (or the canvas origin).
    pub fn new(scene: &Scene) -> Self {
        let mut view = Self { origin: (0.0, 0.0) };
        let primary = scene.primary().map(|p| p.id().clone());
        let nodes = view.nodes(scene);
        let centre = nodes
            .iter()
            .find(|n| Some(&n.page) == primary.as_ref())
            .or(nodes.first())
            .map(|n| n.rect);
        if let Some(rect) = centre {
            // The note's top stays in view when it is taller than the
            // window.
            let x = (scene.width - rect.w) / 2.0 - rect.x;
            let top = (scene.height - rect.h) / 2.0;
            let y = top.max(scene.metrics.px(PADDING)) - rect.y;
            view.origin = (x, y);
        }
        view
    }

    /// Moves the canvas by (`dx`, `dy`) physical pixels.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.origin = (self.origin.0 + dx, self.origin.1 + dy);
    }

    /// Every note's frame on screen: where the layout puts it, as tall as
    /// its text needs if that is more than the layout's estimate.
    pub fn nodes(&self, scene: &Scene) -> Vec<Node> {
        let m = scene.metrics;
        let places = layout(scene.document);
        let pad = m.px(NODE_PAD);
        scene
            .document
            .pages()
            .iter()
            .filter_map(|page| {
                let place = places.get(page.id())?;
                let w = m.px(place.width as f32);
                let text = page_layout(page, text_columns(w, pad, scene), m);
                Some(Node {
                    page: page.id().clone(),
                    rect: Rect {
                        x: self.origin.0 + m.px(place.x as f32),
                        y: self.origin.1 + m.px(place.y as f32),
                        w,
                        h: m.px(place.height as f32).max(text.height + 2.0 * pad),
                    },
                })
            })
            .collect()
    }

    /// Paints the canvas over the whole window. The main note is framed
    /// in the selection color.
    pub fn draw(&self, canvas: &mut Canvas, fonts: &mut Fonts, scene: &Scene) {
        let (m, theme) = (scene.metrics, scene.theme);
        canvas.clear(theme.background.0);
        let window = Rect {
            x: 0.0,
            y: 0.0,
            w: scene.width,
            h: scene.height,
        };
        let primary = scene.primary().map(|p| p.id().clone());
        let (bw, pad) = (border_width(m), m.px(NODE_PAD));
        for node in self.nodes(scene) {
            let rect = node.rect;
            let visible = rect.intersect(&window);
            if visible.w <= 0.0 || visible.h <= 0.0 {
                continue;
            }
            let Some(page) = scene.document.page(&node.page) else {
                continue;
            };
            let frame = if Some(&node.page) == primary.as_ref() {
                theme.selection.0
            } else {
                theme.border.0
            };
            rect.fill(canvas, frame);
            let inner = Rect {
                x: rect.x + bw,
                y: rect.y + bw,
                w: rect.w - 2.0 * bw,
                h: rect.h - 2.0 * bw,
            };
            inner.fill(canvas, theme.background.0);
            let text = page_layout(page, text_columns(rect.w, pad, scene), m);
            let area = TextArea {
                layout: &text,
                x: rect.x + pad,
                origin: rect.y + pad,
                clip: inner.intersect(&window),
            };
            draw_page(canvas, fonts, scene, page, &area, false, None);
        }
    }
}

/// Columns of text in a note frame `w` pixels wide.
fn text_columns(w: f32, pad: f32, scene: &Scene) -> usize {
    ((w - 2.0 * pad) / scene.metrics.advance()).floor().max(1.0) as usize
}
