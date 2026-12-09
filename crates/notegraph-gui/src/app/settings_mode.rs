//! The settings editor's part of the app: opening it, keys, clicks
//! and drags in it, its font pickers and dialogs, and applying changes.

use std::time::Instant;

use notegraph_core::settings::{
    default_settings, kind_of, store, view_text, Kind, Scope, Values, Wallpaper, INFO_FONT,
    INFO_STYLE, SETTINGS_BG,
};
use notegraph_core::{EditCommand, Settings};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};
use winit::window::CursorIcon;

use super::{App, Mode, PickerKey, Target, PAGE_FRACTION};
use crate::fonts;
use crate::keymap::Shortcut;
use crate::overlay::{Confirm, ConfirmButton, PickItem, Picker};
use crate::settings_view::{font_default_label, SettingsEditor, SettingsHit, StyleChoice};
use crate::storage;
use crate::view::BarPart;

impl App {
    /// Opens the settings editor on the notes file's settings, with the
    /// defaults for any it does not set.
    pub(super) fn open_settings(&mut self, now: Instant) {
        self.mode = Mode::Settings(Box::new(self.settings_editor(Scope::File)));
        self.blink.restart(now);
    }

    /// A settings editor on the notes file's settings or on the user's
    /// defaults.
    pub(super) fn settings_editor(&self, scope: Scope) -> SettingsEditor {
        let text = match scope {
            Scope::File => view_text(scope, &self.file.settings, &self.defaults),
            Scope::Defaults => view_text(scope, &self.defaults, &Values::new()),
        };
        SettingsEditor::new(&text, scope)
    }

    /// The text "Reset to defaults" puts in an editor on `scope`: the
    /// user's defaults for a file, the built-in ones for the defaults.
    fn reset_text(&self, scope: Scope) -> String {
        match scope {
            Scope::File => view_text(scope, &Values::new(), &self.defaults),
            Scope::Defaults => default_settings(scope),
        }
    }

    /// Stores the settings editor's text in the notes file (saved with
    /// it) or in the user's defaults file, and applies it, after every
    /// edit.
    pub(super) fn settings_changed(&mut self, scope: Scope, text: &str) {
        match scope {
            Scope::File => {
                let before = self.file.settings.clone();
                store(text, &mut self.file.settings, &self.defaults);
                if self.file.settings != before {
                    self.unsaved_since.get_or_insert(Instant::now());
                }
                self.apply_settings(Settings::parse(text, &self.settings));
            }
            Scope::Defaults => {
                let before = self.defaults.clone();
                store(text, &mut self.defaults, &Values::new());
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
        let keep_open = if let Some((name, mut picker)) = editor.picker.take() {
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

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Draws the background picker, then scrolled, as PPM images into
    /// `$SWATCH_DIR`; run with `--ignored`.
    #[test]
    #[ignore]
    fn dump_background_picker() {
        use crate::canvas::Canvas;
        use crate::view::{Fonts, Metrics};
        let Ok(dir) = std::env::var("SWATCH_DIR") else {
            return;
        };
        let mut fonts = Fonts::load("", crate::view::FONT_SIZE).unwrap();
        let m = Metrics::new(&mut fonts, 1.0);
        let theme = notegraph_core::Theme::default();
        let (w, h) = (1200usize, 500usize);
        let mut picker = background_picker("starfield");
        for (n, scroll) in [(1, 0), (2, 5)] {
            picker.scroll_by(scroll);
            let mut pixels = vec![theme.surface.0; w * h];
            let mut canvas = Canvas::new(&mut pixels, w, h);
            picker.draw(
                &mut canvas,
                &mut fonts,
                &m,
                &theme,
                w as f32,
                h as f32,
                false,
            );
            let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
            for p in &pixels {
                out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
            std::fs::write(format!("{dir}/picker{n}.ppm"), out).unwrap();
        }
    }
}
