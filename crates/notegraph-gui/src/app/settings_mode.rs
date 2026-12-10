//! The settings editor's part of the app: opening it, keys, clicks
//! and drags in it, its font pickers and dialogs, and applying changes.

use std::time::Instant;

use notegraph_core::settings::{
    default_settings_with_keys, key_chord, kind_of, store_with_keys, view_text_with_keys, Kind,
    Scope, Values, Wallpaper, INFO_FONT, INFO_STYLE, SETTINGS_BG,
};
use notegraph_core::{EditCommand, Settings};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};
use winit::window::CursorIcon;

use super::{App, Mode, PickerKey, Target, PAGE_FRACTION};
use crate::fonts;
use crate::keymap::{self, Shortcut};
use crate::overlay::{Confirm, ConfirmButton, PickItem, Picker};
use crate::settings_view::{font_default_label, SettingsEditor, SettingsHit, StyleChoice};
use crate::storage;
use crate::view::BarPart;

impl App {
    /// Opens the settings editor on the notes file's settings, with the
    /// defaults for any it does not set.
    pub(super) fn open_settings(&mut self, now: Instant) {
        self.enter_mode(Mode::Settings(Box::new(self.settings_editor(Scope::File))));
        self.blink.restart(now);
    }

    /// A settings editor on the notes file's settings or on the user's
    /// defaults.
    pub(super) fn settings_editor(&self, scope: Scope) -> SettingsEditor {
        let keys = keymap::key_settings();
        let text = match scope {
            Scope::File => view_text_with_keys(scope, &self.file.settings, &self.defaults, &keys),
            Scope::Defaults => view_text_with_keys(scope, &self.defaults, &Values::new(), &keys),
        };
        SettingsEditor::new(&text, scope)
    }

    /// The text "Reset to defaults" puts in an editor on `scope`: the
    /// user's defaults for a file, the built-in ones for the defaults.
    fn reset_text(&self, scope: Scope) -> String {
        let keys = keymap::key_settings();
        match scope {
            Scope::File => view_text_with_keys(scope, &Values::new(), &self.defaults, &keys),
            Scope::Defaults => default_settings_with_keys(scope, &keys),
        }
    }

    /// Stores the settings editor's text in the notes file (saved with
    /// it) or in the user's defaults file, and applies it, after every
    /// edit.
    pub(super) fn settings_changed(&mut self, scope: Scope, text: &str) {
        let keys = keymap::key_settings();
        match scope {
            Scope::File => {
                let before = self.file.settings.clone();
                store_with_keys(text, &mut self.file.settings, &self.defaults, &keys);
                if self.file.settings != before {
                    self.unsaved_since.get_or_insert(Instant::now());
                }
                self.apply_settings(Settings::parse(text, &self.settings));
            }
            Scope::Defaults => {
                let before = self.defaults.clone();
                store_with_keys(text, &mut self.defaults, &Values::new(), &keys);
                if self.defaults != before {
                    if let Err(err) = storage::save_defaults(&self.defaults_path, &self.defaults) {
                        let path = self.defaults_path.display();
                        self.set_status(format!("Could not save {path}: {err}"));
                    }
                }
                let settings = Settings::from_values(&self.file.settings, &self.defaults);
                self.apply_settings(settings);
            }
        }
    }

    /// Puts `value` into setting `name` in the settings editor.
    fn set_setting(&mut self, editor: &mut SettingsEditor, name: &str, value: &str) {
        editor.set_value(name, value);
        self.settings_changed(editor.scope, &editor.text());
    }

    /// The chord `action` falls back to in an editor on `scope`: the
    /// user's default for a file (else the built-in one), the built-in
    /// one for the defaults.
    fn default_key_chord(&self, action: &str, scope: Scope) -> String {
        match scope {
            Scope::File => key_chord(&self.defaults, action)
                .or_else(|| keymap::default_key(action).map(str::to_owned))
                .unwrap_or_default(),
            Scope::Defaults => keymap::default_key(action).unwrap_or_default().to_owned(),
        }
    }

    /// Makes wallpaper `name` the file's map background, as the
    /// settings view would.
    pub(super) fn set_wallpaper(&mut self, name: &str) {
        if Wallpaper::parse(name).is_none() {
            return;
        }
        let mut editor = self.settings_editor(Scope::File);
        self.set_setting(&mut editor, SETTINGS_BG, name);
    }

    /// Makes `percent` the file's note width or height setting
    /// (`name`), as the settings view would.
    pub(super) fn set_note_size(&mut self, name: &str, percent: u8) {
        let mut editor = self.settings_editor(Scope::File);
        self.set_setting(&mut editor, name, &percent.to_string());
    }

    /// The list of a choice setting's values, `current` selected.
    fn choice_picker(name: &str, choices: &[&str], current: &str) -> Picker {
        if name == SETTINGS_BG {
            return background_picker(current);
        }
        let items = choices.iter().map(|c| PickItem::plain(*c)).collect();
        Picker::new("choose a value", items, false, "No such value").with_value(current)
    }

    /// Puts every setting back to its default, after confirmation.
    fn reset_settings(&mut self, editor: &mut SettingsEditor) {
        editor.reset(&self.reset_text(editor.scope));
        self.settings_changed(editor.scope, &editor.text());
    }

    /// The picker for font setting `name`: its default, then every
    /// installed monospace family, with `current` selected.
    fn font_picker(&self, name: &str, current: &str) -> Picker {
        let default = PickItem {
            label: font_default_label(name, &self.system_font),
            value: String::new(),
            group: "",
        };
        let families = fonts::monospace_families().into_iter().map(PickItem::plain);
        let items = std::iter::once(default).chain(families).collect();
        let hint = if name == INFO_FONT {
            "choose the info font"
        } else {
            "choose the font"
        };
        Picker::new(hint, items, false, "No matching fonts").with_value(current)
    }

    /// A key press in the settings editor.
    pub(super) fn settings_key(&mut self, mut editor: Box<SettingsEditor>, event: &KeyEvent) {
        let key = &event.logical_key;
        let escape = *key == Key::Named(NamedKey::Escape);
        let enter = *key == Key::Named(NamedKey::Enter);
        let keep_open = if let Some(action) = editor.capturing {
            // Capturing a chord for a keys.<action> line: the next key
            // press sets it, Esc cancels, Backspace restores the default.
            match capture_action(key, self.mods()) {
                Capture::Cancel => editor.capturing = None,
                Capture::Clear => {
                    let default = self.default_key_chord(action, editor.scope);
                    self.set_setting(&mut editor, &keymap::key_setting_name(action), &default);
                    editor.capturing = None;
                }
                Capture::Set(chord) => {
                    self.set_setting(&mut editor, &keymap::key_setting_name(action), &chord);
                    editor.capturing = None;
                }
                Capture::Ignore => {}
            }
            true
        } else if let Some((name, mut picker)) = editor.picker.take() {
            match self.picker_key(&mut picker, event) {
                PickerKey::Stay => editor.picker = Some((name, picker)),
                PickerKey::Close => {}
                PickerKey::Chosen(choice) => {
                    let value = choice.into_text();
                    // A typed background must be a texture or a color.
                    if name != SETTINGS_BG || Wallpaper::parse(&value).is_some() {
                        self.set_setting(&mut editor, name, &value);
                    }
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
            self.enter_mode(Mode::Settings(editor));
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
            self.settings_changed(editor.scope, &after);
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
                Some(ConfirmButton::Cancel) | Some(ConfirmButton::Middle) => {}
                // The dialog is modal: other clicks do nothing.
                None => editor.confirm = Some(dialog),
            }
        } else if let Some(mut dialog) = editor.style_dialog.take() {
            match dialog.choice_at(x, y) {
                Some(StyleChoice::Done) => {}
                Some(choice) => {
                    dialog.toggle(choice);
                    let style = dialog.style.to_string();
                    self.set_setting(&mut editor, INFO_STYLE, &style);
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
                SettingsHit::KeyLink(action) => editor.capturing = Some(action),
                SettingsHit::Toggle(name) => match kind_of(name) {
                    // A choice opens the list of its values.
                    Some(Kind::Choice(choices)) => {
                        let picker = Self::choice_picker(name, choices, &editor.value(name));
                        editor.picker = Some((name, picker));
                    }
                    kind => {
                        let next = kind.and_then(|kind| kind.next(&editor.value(name)));
                        if let Some(next) = next {
                            self.set_setting(&mut editor, name, &next);
                        }
                    }
                },
                SettingsHit::Reset => {
                    let lines = vec!["Reset all settings to their defaults?".to_owned()];
                    editor.confirm = Some(Confirm::new(lines, "Reset"));
                }
                SettingsHit::Discard => {
                    let original = editor.original().to_owned();
                    self.settings_changed(editor.scope, &original);
                    return;
                }
                SettingsHit::SwitchScope => {
                    let scope = match editor.scope {
                        Scope::File => Scope::Defaults,
                        Scope::Defaults => Scope::File,
                    };
                    *editor = self.settings_editor(scope);
                }
                SettingsHit::Scrollbar(part) => {
                    if let Some(bar) = editor.scrollbar() {
                        let page = bar.track.h * PAGE_FRACTION;
                        match part {
                            BarPart::Thumb => {
                                self.drag = Some(Target::SettingsBar(y - bar.thumb.y));
                            }
                            BarPart::Before => editor.set_scroll(editor.scroll() - page),
                            BarPart::After => editor.set_scroll(editor.scroll() + page),
                        }
                    }
                }
                SettingsHit::Close => return,
                SettingsHit::Nothing => {}
            }
        }
        self.enter_mode(Mode::Settings(editor));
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

    /// Moves the settings scrollbar's thumb, held `grab` pixels below its
    /// top, to the pointer.
    pub(super) fn drag_settings_bar(&mut self, grab: f32) {
        let (_, y) = self.pointer_xy();
        let Mode::Settings(editor) = &mut self.mode else {
            return;
        };
        if let Some(bar) = editor.scrollbar() {
            editor.set_scroll(bar.scroll_for(y - grab));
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

/// The background picker's entries, in columns by kind: the textures of
/// each category, then every color by name; `first` heads the color
/// column.
fn background_items(first: Option<PickItem>) -> Vec<PickItem> {
    let mut items = Vec::new();
    for category in Wallpaper::CATEGORY_ORDER {
        if category == Wallpaper::COLOR_CATEGORY {
            items.extend(first.clone().map(|item| item.in_group(category)));
            let colors = Wallpaper::color_names();
            items.extend(colors.map(|name| PickItem::plain(name).in_group(category)));
            continue;
        }
        let textures = Wallpaper::ALL
            .into_iter()
            .filter(|w| w.category() == category);
        items.extend(textures.map(|w| PickItem::plain(w.name()).in_group(category)));
    }
    items
}

/// The background picker for inside a group, whose `current` one is
/// its own or, empty, the map's.
pub(super) fn group_background_picker(current: &str) -> Picker {
    let same = PickItem {
        label: GROUP_SAME_AS_MAP.to_owned(),
        value: String::new(),
        group: "",
    };
    let hint = "choose the group's background, or type a color's name or #rrggbb";
    Picker::new(hint, background_items(Some(same)), true, "")
        .in_columns()
        .with_new_text("Enter uses")
        .with_value(current)
}

/// The group background picker's entry for the map's own background.
pub(super) const GROUP_SAME_AS_MAP: &str = "same as the map";

/// The list of map backgrounds, `current` selected, in columns by kind:
/// the textures, and every color by name; any color can also be typed by
/// name or code.
pub(super) fn background_picker(current: &str) -> Picker {
    let hint = "choose a background, or type a color's name or #rrggbb";
    Picker::new(hint, background_items(None), true, "")
        .in_columns()
        .with_new_text("Enter uses")
        .with_value(current)
}

/// What a key press does while a chord is being captured in the settings
/// editor.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Capture {
    /// Esc: keep the chord as it was.
    Cancel,
    /// Backspace: restore the default chord.
    Clear,
    /// A chord the key makes: set it.
    Set(String),
    /// Anything else (a plain key, a lone modifier): keep capturing.
    Ignore,
}

/// The capture for a key press: Esc cancels, Backspace clears to the
/// default, a chord the key makes is captured, anything else is ignored.
fn capture_action(key: &Key, mods: keymap::Mods) -> Capture {
    match key {
        Key::Named(NamedKey::Escape) => Capture::Cancel,
        Key::Named(NamedKey::Backspace) => Capture::Clear,
        _ => keymap::chord_name(key, mods)
            .filter(|chord| notegraph_core::settings::Chord::parse(chord).is_some())
            .map(Capture::Set)
            .unwrap_or(Capture::Ignore),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_mode_takes_a_chord_cancels_with_esc_and_clears_with_backspace() {
        let none = keymap::Mods::default();
        let ctrl = keymap::Mods { ctrl: true, ..none };
        let ctrl_alt = keymap::Mods {
            ctrl: true,
            alt: true,
            ..none
        };
        assert_eq!(
            capture_action(&Key::Named(NamedKey::Escape), none),
            Capture::Cancel
        );
        assert_eq!(
            capture_action(&Key::Named(NamedKey::Backspace), none),
            Capture::Clear
        );
        assert_eq!(
            capture_action(&Key::Character("k".into()), ctrl),
            Capture::Set("Ctrl+K".to_owned())
        );
        assert_eq!(
            capture_action(&Key::Character("s".into()), ctrl_alt),
            Capture::Set("Ctrl+Alt+S".to_owned())
        );
        assert_eq!(
            capture_action(&Key::Named(NamedKey::F5), none),
            Capture::Set("F5".to_owned())
        );
        assert_eq!(
            capture_action(&Key::Character("a".into()), none),
            Capture::Ignore,
            "text"
        );
        assert_eq!(
            capture_action(&Key::Named(NamedKey::Shift), none),
            Capture::Ignore
        );
    }

    #[test]
    fn the_background_picker_has_a_column_per_kind_and_every_color() {
        let picker = background_picker("granite");
        assert_eq!(picker.choice(), Some("granite".to_string()));
        let names: Vec<_> = picker.column_names();
        assert_eq!(names, Wallpaper::CATEGORY_ORDER);
        let colors = picker.column(Wallpaper::COLOR_CATEGORY);
        let all: Vec<_> = Wallpaper::color_names().collect();
        assert_eq!(colors, all, "every color, by name");
        let group = group_background_picker("");
        let colors = group.column(Wallpaper::COLOR_CATEGORY);
        assert_eq!(colors[0], GROUP_SAME_AS_MAP, "heads the color column");
    }
}
