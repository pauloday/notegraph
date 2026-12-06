//! Application state: window, surfaces, editor, context menu, file actions.

use std::time::{Duration, Instant};

use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::Window;

use notegraph_core::Document;

use crate::editor::{Editor, MAX_COLS};
use crate::render::{MenuView, Renderer};

pub const BLINK: Duration = Duration::from_millis(530);

pub struct App {
    pub window: Option<std::rc::Rc<Window>>,
    pub surface: Option<softbuffer::Surface<std::rc::Rc<Window>, std::rc::Rc<Window>>>,
    pub context: Option<softbuffer::Context<std::rc::Rc<Window>>>,
    pub editor: Editor,
    pub renderer: Renderer,
    pub menu: Option<MenuView>,
    pub modifiers: ModifiersState,
    pub mouse: (f32, f32),
    pub show_cursor: bool,
    pub next_blink: Instant,
    pub dirty: bool,
    pub quit: bool,
    pub file_path: Option<std::path::PathBuf>,
}

impl App {
    pub fn new() -> Self {
        App {
            window: None,
            surface: None,
            context: None,
            editor: Editor::new(),
            renderer: Renderer::new(),
            menu: None,
            modifiers: ModifiersState::empty(),
            mouse: (0.0, 0.0),
            show_cursor: true,
            next_blink: Instant::now() + BLINK,
            dirty: true,
            quit: false,
            file_path: None,
        }
    }

    pub fn tick_blink(&mut self, now: Instant) -> bool {
        if now >= self.next_blink {
            self.next_blink = now + BLINK;
            self.show_cursor = !self.show_cursor;
            return true;
        }
        false
    }

    pub fn handle_key(&mut self, key: &Key, text: Option<&str>, state: ElementState) {
        if state != ElementState::Pressed {
            return;
        }
        let ctrl = self.modifiers.contains(ModifiersState::CONTROL);
        match key {
            Key::Named(NamedKey::Enter) => self.editor.newline(),
            Key::Named(NamedKey::Backspace) => self.editor.backspace(),
            Key::Named(NamedKey::Delete) => self.editor.delete(),
            Key::Named(NamedKey::ArrowLeft) => self.editor.move_left(),
            Key::Named(NamedKey::ArrowRight) => self.editor.move_right(),
            Key::Named(NamedKey::ArrowUp) => self.editor.move_vertical(-1, MAX_COLS),
            Key::Named(NamedKey::ArrowDown) => self.editor.move_vertical(1, MAX_COLS),
            Key::Named(NamedKey::Home) => self.editor.move_home(),
            Key::Named(NamedKey::End) => self.editor.move_end(),
            Key::Named(NamedKey::Escape) => self.menu = None,
            Key::Character(c) if ctrl => match c.as_str() {
                "o" => self.open_file(),
                "s" => self.save_file(),
                _ => return,
            },
            Key::Character(_) if !ctrl => {
                if let Some(t) = text {
                    self.editor.insert_str(t);
                }
            }
            _ => {}
        }
        self.show_cursor = true;
        self.dirty = true;
    }

    pub fn handle_mouse(&mut self, state: ElementState, button: MouseButton, x: f32, y: f32) {
        if state != ElementState::Pressed {
            return;
        }
        match button {
            MouseButton::Right => {
                self.menu = Some(MenuView {
                    x,
                    y,
                    items: vec!["Open…  (Ctrl+O)".to_string(), "Save As…  (Ctrl+S)".to_string(), "Quit".to_string()],
                    hover: None,
                });
                self.dirty = true;
            }
            MouseButton::Left => {
                if let Some(menu) = &self.menu {
                    match menu.item_at(x, y) {
                        Some(0) => self.open_file(),
                        Some(1) => self.save_file(),
                        Some(2) => self.quit_requested(),
                        _ => {}
                    }
                    self.menu = None;
                    self.dirty = true;
                    return;
                }
                self.place_cursor(x, y);
            }
            _ => {}
        }
    }

    fn place_cursor(&mut self, x: f32, y: f32) {
        // Hit-test against the last rendered lines.
        let (w, h) = self
            .window
            .as_ref()
            .map(|w| w.inner_size())
            .map(|s| (s.width.max(1), s.height.max(1)))
            .unwrap_or((1, 1));
        let result = self.renderer.render(&self.editor, self.menu.as_ref(), self.show_cursor, w, h);
        let mut best: Option<(usize, usize, usize)> = None; // (para, line, col)
        for hit in &result.line_hits {
            let line_bottom = hit.y + crate::render::LINE_HEIGHT;
            if y >= hit.y - 4.0 && y < line_bottom {
                let col = if hit.w <= 0.0 {
                    0
                } else {
                    ((x - hit.x) / (hit.w / hit.chars.max(1) as f32)).round().max(0.0) as usize
                };
                best = Some((hit.para, hit.line, col.min(hit.chars)));
                break;
            }
        }
        if let Some((para, line, col)) = best {
            let paras = self.editor.paragraphs();
            let base = paras[..para].iter().map(|p| p.len() + 1).sum::<usize>();
            let off = notegraph_core::layout::offset_of(paras[para], line, col, MAX_COLS);
            self.editor.cursor = base + off;
            self.show_cursor = true;
            self.dirty = true;
        }
    }

    pub fn handle_window_event(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = (position.x as f32, position.y as f32)
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.handle_mouse(*state, *button, self.mouse.0, self.mouse.1)
            }
            WindowEvent::KeyboardInput { event, .. } => {
                self.handle_key(&event.logical_key, event.text.as_deref(), event.state)
            }
            _ => {}
        }
    }

    fn document(&self) -> Document {
        let mut doc = Document::new();
        let mut node = notegraph_core::Node::new("page-1");
        node.title = self.editor.title().to_string();
        let paras = self.editor.paragraphs();
        if paras.len() > 1 {
            node.text = paras[1..].join("\n");
        }
        node.width = 480.0;
        node.height = 320.0;
        doc.add_node(node);
        doc
    }

    pub fn open_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON Canvas", &["jsoncanvas", "json"])
            .set_title("Open notegraph")
            .pick_file()
        else {
            return;
        };
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Ok(doc) = Document::from_json(&content) {
                if let Some(node) = doc.nodes.first() {
                    let mut text = node.title.clone();
                    if !node.text.is_empty() {
                        text.push('\n');
                        text.push_str(&node.text);
                    }
                    self.editor = Editor::from_text(text);
                    self.file_path = Some(path);
                    self.dirty = true;
                }
            }
        }
    }

    pub fn save_file(&mut self) {
        let path = rfd::FileDialog::new()
            .add_filter("JSON Canvas", &["jsoncanvas", "json"])
            .set_title("Save notegraph")
            .save_file();
        let Some(path) = path else { return };
        if let Ok(json) = self.document().to_json() {
            let _ = std::fs::write(&path, json);
            self.file_path = Some(path);
        }
    }

    fn quit_requested(&mut self) {
        self.quit = true;
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}
