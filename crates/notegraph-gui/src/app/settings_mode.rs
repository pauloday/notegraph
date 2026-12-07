//! The settings editor's part of the app: opening the file, keys, clicks
//! and drags in it, its font pickers and dialogs, and applying changes.

use std::path::Path;
use std::time::Instant;

use notegraph_core::settings::{complete, default_settings, LINK_FONT, LINK_STYLE};
use notegraph_core::{EditCommand, Settings};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};
use winit::window::CursorIcon;

use super::{App, Mode, PickerKey, Target};
use crate::fonts;
use crate::keymap::Shortcut;
use crate::overlay::{Confirm, ConfirmButton, PickItem, Picker};
use crate::settings_view::{font_default_label, SettingsEditor, SettingsHit, StyleChoice};
use crate::storage;

impl App {
    /// Opens the settings file in the settings editor, creating it with
    /// the defaults if it does not exist.
    pub(super) fn open_settings(&mut self, now: Instant) {
        let path = self.settings_path.clone();
        let text = match storage::read_settings(&path) {
            // Settings added since the file was written show up too.
            Ok(Some(text)) => {
                let completed = complete(&text);
                if completed != text {
                    if let Err(err) = storage::write_atomic(&path, &completed) {
                        self.set_status(format!("Could not update {}: {err}", path.display()));
                    }
                }
                completed
            }
            Ok(None) => {
                let text = default_settings();
                if let Err(err) = storage::write_atomic(&path, &text) {
                    self.set_status(format!("Could not create {}: {err}", path.display()));
                }
                text
            }
            Err(err) => {
                self.set_status(format!("Could not read {}: {err}", path.display()));
                return;
            }
        };
        self.mode = Mode::Settings(Box::new(SettingsEditor::new(path, &text)));
        self.blink.restart(now);
    }

    /// Saves the settings editor's text and applies it, after every edit.
    pub(super) fn settings_changed(&mut self, text: &str, path: &Path) {
        if let Err(err) = storage::write_atomic(path, text) {
            self.set_status(format!("Could not save settings: {err}"));
        }
        self.apply_settings(Settings::parse(text, &self.settings));
    }

    /// Puts `value` into setting `name` in the settings editor.
    fn set_setting(&mut self, editor: &mut SettingsEditor, name: &str, value: &str) {
        editor.set_value(name, value);
        let path = editor.path().to_path_buf();
        self.settings_changed(&editor.text(), &path);
    }

    /// Puts every setting back to its default, after confirmation.
    fn reset_settings(&mut self, editor: &mut SettingsEditor) {
        editor.reset();
        let path = editor.path().to_path_buf();
        self.settings_changed(&editor.text(), &path);
    }

    /// The picker for font setting `name`: its default, then every
    /// installed monospace family, with `current` selected.
    fn font_picker(&self, name: &str, current: &str) -> Picker {
        let default = PickItem {
            label: font_default_label(name, &self.system_font),
            value: String::new(),
        };
        let families = fonts::monospace_families().into_iter().map(PickItem::plain);
        let items = std::iter::once(default).chain(families).collect();
        let label = if name == LINK_FONT {
            "Link font:"
        } else {
            "Font:"
        };
        Picker::new(label, items, false, "No matching fonts").with_value(current)
    }

    /// A key press in the settings editor.
    pub(super) fn settings_key(&mut self, mut editor: Box<SettingsEditor>, event: &KeyEvent) {
        let key = &event.logical_key;
        let escape = *key == Key::Named(NamedKey::Escape);
        let enter = *key == Key::Named(NamedKey::Enter);
        let keep_open = if let Some((name, mut picker)) = editor.picker.take() {
            match self.picker_key(&mut picker, event) {
                PickerKey::Stay => editor.picker = Some((name, picker)),
                PickerKey::Close => {}
                PickerKey::Chosen(font) => {
                    self.set_setting(&mut editor, name, &font.into_text());
                }
            }
            true
        } else if let Some(dialog) = editor.confirm.take() {
            if enter {
                self.reset_settings(&mut editor);
            } else if !escape {
                editor.confirm = Some(dialog);
            }
            true
        } else if let Some(dialog) = editor.style_dialog.take() {
            if !(escape || enter) {
                editor.style_dialog = Some(dialog);
            }
            true
        } else if escape {
            false
        } else {
            self.settings_edit(&mut editor, event);
            true
        };
        if keep_open {
            self.mode = Mode::Settings(editor);
        }
    }

    /// An edit key in the settings editor (no picker or dialog open).
    fn settings_edit(&mut self, editor: &mut SettingsEditor, event: &KeyEvent) {
        let shortcut = self.shortcut(event);
        let before = editor.text();
        match shortcut {
            Some(Shortcut::Paste) => {
                if let Some(text) = self.clipboard_text() {
                    editor.insert(&text);
                }
            }
            Some(Shortcut::Copy | Shortcut::Cut) => {
                let text = editor.selected_text();
                if !text.is_empty() {
                    self.copy(&text);
                    if shortcut == Some(Shortcut::Cut) {
                        editor.apply(EditCommand::Delete);
                    }
                }
            }
            Some(Shortcut::SelectAll) => editor.apply(EditCommand::SelectAll),
            Some(Shortcut::Save) => {}
            None => {
                if let Some(command) = self.command(event) {
                    editor.apply(command);
                }
            }
        }
        let after = editor.text();
        if after != before {
            let path = editor.path().to_path_buf();
            self.settings_changed(&after, &path);
        }
    }

    /// A left click in the settings editor. The editor goes back into
    /// `self.mode` unless the click closed it.
    pub(super) fn settings_click(
        &mut self,
        mut editor: Box<SettingsEditor>,
        x: f32,
        y: f32,
        now: Instant,
    ) {
        let (width, height) = self.window_size();
        let m = &self.metrics;
        if let Some((name, picker)) = editor.picker.take() {
            match picker.item_at(x, y, width, height, m) {
                Some(index) => {
                    if let Some(font) = picker.value_at(index) {
                        self.set_setting(&mut editor, name, &font);
                    }
                }
                None if picker.contains(x, y, width, height, m) => {
                    editor.picker = Some((name, picker));
                }
                // A click outside closes the picker.
                None => {}
            }
        } else if let Some(dialog) = editor.confirm.take() {
            match dialog.button_at(x, y) {
                Some(ConfirmButton::Confirm) => self.reset_settings(&mut editor),
                Some(ConfirmButton::Cancel) => {}
                // The dialog is modal: other clicks do nothing.
                None => editor.confirm = Some(dialog),
            }
        } else if let Some(mut dialog) = editor.style_dialog.take() {
            match dialog.choice_at(x, y) {
                Some(StyleChoice::Done) => {}
                Some(choice) => {
                    dialog.toggle(choice);
                    let style = dialog.style.to_string();
                    self.set_setting(&mut editor, LINK_STYLE, &style);
                    editor.style_dialog = Some(dialog);
                }
                None => editor.style_dialog = Some(dialog),
            }
        } else {
            match editor.hit(x, y, m) {
                SettingsHit::Text(cursor) => {
                    let double = self.is_double_click(Target::Settings, cursor, now);
                    let moved = if double {
                        editor.select_word(cursor)
                    } else {
                        editor.move_to(cursor, self.modifiers.shift_key())
                    };
                    // Clicks on comments and names place nothing.
                    if moved || double {
                        self.press(Target::Settings, cursor, double, now);
                    }
                }
                SettingsHit::FontLink(name) => {
                    let current = editor.value(name);
                    editor.picker = Some((name, self.font_picker(name, &current)));
                }
                SettingsHit::StyleLink => editor.open_style_dialog(),
                SettingsHit::Toggle(name) => {
                    let on = editor.value(name).trim() == "true";
                    self.set_setting(&mut editor, name, if on { "false" } else { "true" });
                }
                SettingsHit::Reset => {
                    let lines = vec!["Reset all settings to their defaults?".to_owned()];
                    editor.confirm = Some(Confirm::new(lines, "Reset"));
                }
                SettingsHit::Discard => {
                    let original = editor.original().to_owned();
                    let path = editor.path().to_path_buf();
                    self.settings_changed(&original, &path);
                    return;
                }
                SettingsHit::Close => return,
                SettingsHit::Nothing => {}
            }
        }
        self.mode = Mode::Settings(editor);
    }

    /// Extends the settings selection to the pointer, within one value.
    pub(super) fn drag_settings(&mut self) {
        let (x, y) = self.pointer_xy();
        let Mode::Settings(editor) = &mut self.mode else {
            return;
        };
        let Some(cursor) = editor.text_at(x, y, &self.metrics) else {
            return;
        };
        if editor.move_to(cursor, true) {
            editor.follow_cursor = true;
            self.blink.restart(Instant::now());
            self.request_redraw();
        }
    }

    /// Hover in the settings editor: what is highlighted, and the pointer
    /// shape.
    pub(super) fn settings_hover(&mut self, x: f32, y: f32) -> CursorIcon {
        let (width, height) = self.window_size();
        let Mode::Settings(editor) = &mut self.mode else {
            return CursorIcon::Default;
        };
        let m = &self.metrics;
        if let Some((_, picker)) = &mut editor.picker {
            picker.set_hover(picker.item_at(x, y, width, height, m));
            return CursorIcon::Default;
        }
        if let Some(dialog) = &mut editor.confirm {
            let button = dialog.button_at(x, y);
            dialog.hover = button;
            return button.map_or(CursorIcon::Default, |_| CursorIcon::Pointer);
        }
        if let Some(dialog) = &mut editor.style_dialog {
            let choice = dialog.choice_at(x, y);
            dialog.hover = choice;
            return choice.map_or(CursorIcon::Default, |_| CursorIcon::Pointer);
        }
        let hit = editor.hit(x, y, m);
        let link = !matches!(hit, SettingsHit::Text(_) | SettingsHit::Nothing);
        editor.hover = if link { hit } else { SettingsHit::Nothing };
        match hit {
            SettingsHit::Text(_) => CursorIcon::Text,
            SettingsHit::Nothing => CursorIcon::Default,
            _ => CursorIcon::Pointer,
        }
    }
}
