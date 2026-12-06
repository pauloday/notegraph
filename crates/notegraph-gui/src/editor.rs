//! A custom-drawn plain-text editor widget backed by the core `TextBuffer`.
//!
//! The widget is hand-drawn rather than built on `Fl_Text_Editor` because
//! upcoming features (90-column wrapping, paragraph blocks, markdown preview)
//! need full control over layout and painting.

use std::cell::RefCell;
use std::rc::Rc;

use fltk::{app, draw, enums::*, prelude::*, widget::Widget};
use notegraph_core::{column_at_x, Cursor, TextBuffer, Viewport};

use crate::keymap::command_for;

const FONT: Font = Font::Courier;
const FONT_SIZE: i32 = 16;
const PADDING: i32 = 12;
const CURSOR_WIDTH: i32 = 2;
/// Half-period of the cursor blink, in seconds (the common desktop default).
const BLINK_INTERVAL: f64 = 0.53;

const BACKGROUND: Color = Color::White;
const TEXT_COLOR: Color = Color::from_rgb(0x20, 0x20, 0x20);

#[derive(Default)]
struct State {
    buffer: TextBuffer,
    viewport: Viewport,
    /// Whether this widget has keyboard focus; the cursor only shows then.
    focused: bool,
    cursor_visible: bool,
    /// Set by input so the next blink tick keeps the cursor solid while the
    /// user is typing or moving it.
    hold_blink: bool,
}

impl State {
    /// Called after any input that changes the text or the cursor.
    fn touch(&mut self) {
        self.cursor_visible = true;
        self.hold_blink = true;
    }
}

pub struct Editor {
    widget: Widget,
}

impl Editor {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        let mut widget = Widget::new(x, y, w, h, None);
        widget.set_color(BACKGROUND);
        widget.set_frame(FrameType::FlatBox);

        let state = Rc::new(RefCell::new(State::default()));
        widget.draw({
            let state = state.clone();
            move |w| draw_editor(w, &mut state.borrow_mut())
        });
        widget.handle({
            let state = state.clone();
            move |w, event| handle_event(w, event, &state)
        });
        start_blinking(widget.clone(), state);

        Self { widget }
    }

    pub fn widget(&self) -> &Widget {
        &self.widget
    }

    pub fn focus(&mut self) {
        // Failing to take focus is harmless: the user can click the editor.
        let _ = self.widget.take_focus();
    }
}

fn start_blinking(mut widget: Widget, state: Rc<RefCell<State>>) {
    app::add_timeout3(BLINK_INTERVAL, move |handle| {
        {
            let mut state = state.borrow_mut();
            state.cursor_visible = state.focused && (state.hold_blink || !state.cursor_visible);
            state.hold_blink = false;
        }
        widget.redraw();
        app::repeat_timeout3(BLINK_INTERVAL, handle);
    });
}

fn set_font() {
    draw::set_font(FONT, FONT_SIZE);
}

fn line_height() -> i32 {
    set_font();
    draw::height()
}

fn visible_rows(widget: &Widget) -> usize {
    ((widget.h() - 2 * PADDING) / line_height()).max(1) as usize
}

fn draw_editor(w: &mut Widget, state: &mut State) {
    let rows = visible_rows(w);
    state.viewport.scroll_to(state.buffer.cursor().line, rows);

    draw::push_clip(w.x(), w.y(), w.w(), w.h());
    draw::draw_rect_fill(w.x(), w.y(), w.w(), w.h(), BACKGROUND);

    set_font();
    let height = draw::height();
    let baseline = height - draw::descent();
    let left = w.x() + PADDING;
    let top = w.y() + PADDING;

    draw::set_draw_color(TEXT_COLOR);
    let first = state.viewport.top;
    for (row, line) in state
        .buffer
        .lines()
        .iter()
        .skip(first)
        .take(rows + 1)
        .enumerate()
    {
        draw::draw_text(line, left, top + row as i32 * height + baseline);
    }

    if state.cursor_visible {
        let Cursor { line, col } = state.buffer.cursor();
        let text = &state.buffer.lines()[line];
        let prefix: String = text.chars().take(col).collect();
        let x = left + draw::width(&prefix).round() as i32;
        let y = top + (line - first) as i32 * height;
        draw::draw_rect_fill(x, y, CURSOR_WIDTH, height, TEXT_COLOR);
    }
    draw::pop_clip();
}

/// Event handler. The state is borrowed only around pure state updates:
/// FLTK calls such as `take_focus` and `paste_text` can synchronously
/// re-enter this handler (with `Focus` or `Paste`), which must not find the
/// state already borrowed.
fn handle_event(w: &mut Widget, event: Event, state: &RefCell<State>) -> bool {
    match event {
        Event::Focus | Event::Unfocus => {
            let mut state = state.borrow_mut();
            state.focused = event == Event::Focus;
            state.cursor_visible = state.focused;
            w.redraw();
            true
        }
        Event::Push => {
            let _ = w.take_focus();
            let mut state = state.borrow_mut();
            place_cursor_at_pointer(w, &mut state);
            state.touch();
            w.redraw();
            true
        }
        Event::KeyDown => {
            let modified = app::is_event_ctrl() || app::is_event_alt() || app::is_event_command();
            let key = app::event_key();
            if modified && key == Key::from_char('v') {
                app::paste_text(&*w);
                return true;
            }
            match command_for(key, &app::event_text(), modified) {
                Some(command) => {
                    let mut state = state.borrow_mut();
                    state.buffer.apply(command);
                    state.touch();
                    w.redraw();
                    true
                }
                // Swallow Tab so it does not move focus away from the editor.
                None => key == Key::Tab,
            }
        }
        Event::Paste => {
            let mut state = state.borrow_mut();
            state.buffer.insert(&app::event_text());
            state.touch();
            w.redraw();
            true
        }
        _ => false,
    }
}

fn place_cursor_at_pointer(w: &Widget, state: &mut State) {
    let height = line_height();
    let row = ((app::event_y() - w.y() - PADDING).max(0) / height) as usize;
    let line = (state.viewport.top + row).min(state.buffer.line_count() - 1);
    let x = f64::from(app::event_x() - w.x() - PADDING);
    let col = column_at_x(&state.buffer.lines()[line], x, draw::width);
    state.buffer.set_cursor(Cursor { line, col });
}
