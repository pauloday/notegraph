use super::*;
use crate::view::FONT_SIZE;

fn fonts() -> Fonts {
    Fonts::load("", FONT_SIZE).expect("a monospace font must be installed")
}

fn metrics() -> Metrics {
    Metrics::new(&mut fonts(), 1.0)
}

fn spec() -> MenuSpec {
    MenuSpec {
        can_copy: true,
        can_paste: true,
        delete: Some("Notes".into()),
        table: None,
        colors: ColorChoices::default(),
    }
}

/// Centre y of entry `index` in `menu`.
fn entry_y(menu: &Menu, index: usize, m: &Metrics) -> f32 {
    let above: f32 = menu.entries[..index]
        .iter()
        .map(|e| entry_height(e, m))
        .sum();
    menu.rect.y + m.px(MENU_PAD_Y) + above + entry_height(&menu.entries[index], m) / 2.0
}

#[test]
fn a_picker_previews_the_hovered_entry_else_the_selected_one() {
    let items = ["a", "b", "c"].map(PickItem::plain).to_vec();
    let mut picker = Picker::new("pick one", items, false, "None").with_value("b");
    assert_eq!(picker.previewed().as_deref(), Some("b"));
    picker.set_hover(Some(2));
    assert_eq!(picker.previewed().as_deref(), Some("c"));
    picker.set_hover(None);
    assert_eq!(picker.previewed().as_deref(), Some("b"));
}

#[test]
fn menu_lists_every_command() {
    let m = metrics();
    let menu = Menu::new(&spec(), 10.0, 10.0, 800.0, 600.0, &m);
    let actions: Vec<_> = (0..menu.commands().count())
        .filter_map(|i| menu.action(i))
        .collect();
    assert_eq!(
        actions,
        [
            MenuAction::Map,
            MenuAction::Index,
            MenuAction::Checklist,
            MenuAction::NewNote,
            MenuAction::NewLogNote,
            MenuAction::NewFileNote,
            MenuAction::DeleteNote,
            MenuAction::NewCanvas,
            MenuAction::LinkCanvas,
            MenuAction::ToggleScratchPad,
            MenuAction::ExtractParagraphLinked,
            MenuAction::ExtractParagraphUnlinked,
            MenuAction::NewLinkedNote,
            MenuAction::Cut,
            MenuAction::Copy,
            MenuAction::Paste,
            MenuAction::NoteFromSelection { linked: false },
            MenuAction::NoteFromSelection { linked: true },
            MenuAction::Open,
            MenuAction::Help,
            MenuAction::Settings,
        ]
    );
}

#[test]
fn a_menu_opened_in_a_table_edits_it() {
    let m = metrics();
    let actions = |table| {
        let spec = MenuSpec { table, ..spec() };
        let menu = Menu::new(&spec, 10.0, 10.0, 800.0, 600.0, &m);
        (0..menu.commands().count())
            .filter_map(|i| menu.action(i))
            .collect::<Vec<_>>()
    };
    let table = actions(Some((0, 2)));
    let start = table.iter().position(|a| *a == MenuAction::AddRow).unwrap();
    assert_eq!(
        table[start..start + 4],
        [
            MenuAction::AddRow,
            MenuAction::DeleteRow,
            MenuAction::AddColumn,
            MenuAction::DeleteColumn,
        ]
    );
    let one_column = actions(Some((0, 1)));
    assert!(!one_column.contains(&MenuAction::DeleteColumn), "keeps one");
    assert!(!actions(None).contains(&MenuAction::AddRow));
}

#[test]
fn disabled_items_and_separators_are_not_clickable() {
    let m = metrics();
    let spec = MenuSpec {
        can_copy: false,
        ..spec()
    };
    let menu = Menu::new(&spec, 0.0, 0.0, 800.0, 600.0, &m);
    let x = menu.rect.x + 20.0;
    let copy = row_of(&menu, MenuAction::Copy);
    assert_eq!(
        menu.item_at(x, entry_y(&menu, copy, &m), &m),
        None,
        "Copy is disabled"
    );
    let paste = row_of(&menu, MenuAction::Paste);
    assert!(menu.item_at(x, entry_y(&menu, paste, &m), &m).is_some());
    let separator = menu
        .entries
        .iter()
        .position(|e| matches!(e, Entry::Separator))
        .unwrap();
    assert_eq!(
        menu.item_at(x, entry_y(&menu, separator, &m), &m),
        None,
        "separator"
    );
    assert_eq!(menu.item_at(x, menu.rect.y + menu.rect.h + 5.0, &m), None);
}

#[test]
fn selected_text_offers_new_notes_side_by_side() {
    let m = metrics();
    let menu = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
    let row = menu.entries.iter().position(|e| {
        matches!(e, Entry::Items(items)
            if items[0].action == MenuAction::NoteFromSelection { linked: false })
    });
    let Some(Entry::Items(items)) = row.map(|r| &menu.entries[r]) else {
        panic!("no row of new notes");
    };
    let labels: Vec<_> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["Create new note", "Create new linked note"]);
    let plain = Menu::new(
        &MenuSpec {
            can_copy: false,
            ..spec()
        },
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    let actions: Vec<_> = (0..plain.commands().count())
        .filter_map(|i| plain.action(i))
        .collect();
    assert!(!actions.contains(&MenuAction::NoteFromSelection { linked: true }));
}

#[test]
fn map_and_index_share_the_top_row_and_new_notes_split_the_next() {
    let m = metrics();
    let menu = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
    let at_col = |col: f32| menu.rect.x + m.px(MENU_PAD_X) + col * m.advance();
    let action = |row, col| {
        menu.item_at(at_col(col), entry_y(&menu, row, &m), &m)
            .and_then(|i| menu.action(i))
    };
    // "Map | Index | Checklist" now share the row evenly, each
    // centred in its third.
    let share = menu.columns as f32 / 3.0;
    assert_eq!(action(0, share * 0.5), Some(MenuAction::Map));
    assert_eq!(action(0, share * 1.5), Some(MenuAction::Index));
    assert_eq!(action(0, share * 2.5), Some(MenuAction::Checklist));
    assert!(matches!(menu.entries[1], Entry::Separator));
    // Below, a section of its own: each new note command owns a third
    // of the menu's width, its label centred in it.
    let third = menu.columns as f32 / 3.0;
    let new = [
        MenuAction::NewNote,
        MenuAction::NewLogNote,
        MenuAction::NewFileNote,
    ];
    for (k, expected) in new.iter().enumerate() {
        let k = k as f32;
        assert_eq!(action(2, k * third + 0.5).as_ref(), Some(expected));
        assert_eq!(action(2, (k + 1.0) * third - 0.5).as_ref(), Some(expected));
    }
    assert!(matches!(menu.entries[3], Entry::Separator));
    let cols: Vec<_> = menu
        .commands()
        .filter(|(row, ..)| *row == 2)
        .map(|(_, _, cols)| cols)
        .collect();
    let middle = |c: &std::ops::Range<usize>| (c.start + c.end) as f32 / 2.0;
    for (k, cols) in cols.iter().enumerate() {
        let centre = (k as f32 + 0.5) * third;
        assert!((middle(cols) - centre).abs() <= 1.0, "centred in its third");
    }
    let map = Menu::map(
        &ColorChoices::default(),
        None,
        None,
        false,
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    let rows: Vec<Vec<_>> = (0..3)
        .map(|r| {
            map.commands()
                .filter(|(row, ..)| *row == r)
                .map(|(_, item, _)| item.action.clone())
                .collect()
        })
        .collect();
    assert_eq!(
        rows[0],
        [MenuAction::Index, MenuAction::Checklist],
        "Index and the checklist first on the map"
    );
    assert_eq!(rows[2], new, "then the new notes, split");
}

#[test]
fn the_map_menu_offers_the_file_commands_with_settings_last() {
    let m = metrics();
    let actions = |menu: &Menu| -> Vec<_> {
        (0..menu.commands().count())
            .filter_map(|i| menu.action(i))
            .collect()
    };
    let on_note = Menu::map(
        &ColorChoices::default(),
        Some(MapNote {
            title: "A",
            pinned: false,
            border: None,
            resized: false,
        }),
        None,
        false,
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    // Only what is for the note: no file commands.
    assert_eq!(
        actions(&on_note),
        [
            MenuAction::NoteBorder(BorderTheme::Rounded),
            MenuAction::NoteBorder(BorderTheme::Square),
            MenuAction::NoteBorder(BorderTheme::Chamfer),
            MenuAction::Pin,
            MenuAction::ResizeNote,
            MenuAction::DeleteNote,
            MenuAction::NewCanvas,
            MenuAction::LinkCanvas,
            MenuAction::Settings,
            MenuAction::Submenu(0)
        ],
        "only what is for the note, and the map menu beside it"
    );
    let pinned = Menu::map(
        &ColorChoices::default(),
        Some(MapNote {
            title: "A",
            pinned: true,
            border: None,
            resized: false,
        }),
        None,
        false,
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    assert!(actions(&pinned).contains(&MenuAction::Unpin));
    assert!(!actions(&pinned).contains(&MenuAction::Pin));
    let menu = Menu::map(
        &ColorChoices::default(),
        None,
        None,
        false,
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    assert!(
        !actions(&menu).contains(&MenuAction::DeleteNote),
        "not on the background"
    );
    assert_eq!(
        actions(&menu),
        [
            MenuAction::Index,
            MenuAction::Checklist,
            MenuAction::NewNote,
            MenuAction::NewLogNote,
            MenuAction::NewFileNote,
            MenuAction::ToggleLinks,
            MenuAction::Background,
            MenuAction::NewCanvas,
            MenuAction::LinkCanvas,
            MenuAction::ToggleScratchPad,
            MenuAction::Open,
            MenuAction::Help,
            MenuAction::Settings,
        ]
    );
    let editor = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
    assert_eq!(actions(&editor).last(), Some(&MenuAction::Settings));
}

#[test]
fn a_linked_canvas_has_the_maps_menu_open_in_window_and_unlink() {
    let m = metrics();
    let actions = |menu: &Menu| -> Vec<_> {
        (0..menu.commands().count())
            .filter_map(|i| menu.action(i))
            .collect()
    };
    let linked = ColorChoices {
        unlink: true,
        ..ColorChoices::default()
    };
    for grouping in [false, true] {
        let sizes = Some((100.0, (!grouping).then_some(100.0)));
        let root = Menu::map(
            &ColorChoices::default(),
            None,
            sizes,
            grouping,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        let menu = Menu::map(&linked, None, sizes, grouping, 0.0, 0.0, 800.0, 600.0, &m);
        // The root's commands, "Open in new window" and "Unlink
        // canvas" after the canvas row.
        let mut want = actions(&root);
        let at = want
            .iter()
            .position(|a| *a == MenuAction::LinkCanvas)
            .unwrap();
        want.insert(at + 1, MenuAction::OpenCanvasWindow);
        want.insert(at + 2, MenuAction::UnlinkCanvas);
        assert_eq!(actions(&menu), want, "the map's own menu, no submenu");
        assert!(menu.subs.is_empty());
    }
    // On a note there, the note's menu, with the map's beside it.
    let note = || MapNote {
        title: "A",
        pinned: false,
        border: None,
        resized: false,
    };
    let menu = Menu::map(
        &linked,
        Some(note()),
        None,
        false,
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    assert!(!actions(&menu).contains(&MenuAction::UnlinkCanvas));
    assert!(!actions(&menu).contains(&MenuAction::OpenCanvasWindow));
    let map = &menu.subs[0];
    assert!(actions(map).contains(&MenuAction::UnlinkCanvas));
    assert!(actions(map).contains(&MenuAction::OpenCanvasWindow));
}

#[test]
fn the_scratch_pad_shows_and_hides_from_the_menus_and_is_never_unlinked() {
    let m = metrics();
    let actions = |menu: &Menu| -> Vec<_> {
        (0..menu.commands().count())
            .filter_map(|i| menu.action(i))
            .collect()
    };
    let label = |menu: &Menu| {
        menu.commands()
            .find(|(_, i, _)| i.action == MenuAction::ToggleScratchPad)
            .map(|(_, i, _)| i.label.clone())
    };
    let map =
        |colors: &ColorChoices| Menu::map(colors, None, None, false, 0.0, 0.0, 800.0, 600.0, &m);
    let hidden = map(&ColorChoices::default());
    assert_eq!(label(&hidden).as_deref(), Some("Show scratch pad"));
    let shown = ColorChoices {
        scratch_shown: true,
        ..ColorChoices::default()
    };
    assert_eq!(label(&map(&shown)).as_deref(), Some("Hide scratch pad"));
    let on = ColorChoices {
        unlink: true,
        scratch_shown: true,
        on_scratch: true,
        ..ColorChoices::default()
    };
    let menu = map(&on);
    assert!(actions(&menu).contains(&MenuAction::OpenCanvasWindow));
    assert!(!actions(&menu).contains(&MenuAction::UnlinkCanvas));
    assert_eq!(label(&menu).as_deref(), Some("Hide scratch pad"));
    let editor = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
    assert_eq!(label(&editor).as_deref(), Some("Show scratch pad"));
    // With scratch notes going in a group, showing it is greyed out.
    let enabled = |menu: &Menu| {
        menu.commands()
            .find(|(_, i, _)| i.action == MenuAction::ToggleScratchPad)
            .map(|(_, i, _)| i.enabled)
    };
    let grouped = ColorChoices {
        scratch_group: true,
        ..ColorChoices::default()
    };
    assert_eq!(enabled(&hidden), Some(true));
    assert_eq!(enabled(&map(&grouped)), Some(false));
    let shown_grouped = ColorChoices {
        scratch_shown: true,
        scratch_group: true,
        ..ColorChoices::default()
    };
    assert_eq!(
        enabled(&map(&shown_grouped)),
        Some(true),
        "hiding still works"
    );
}

#[test]
fn the_note_and_group_menus_offer_their_own_border_theme() {
    let m = crate::view::test_metrics();
    let note = MapNote {
        title: "A",
        pinned: false,
        border: Some(BorderTheme::Square),
        resized: false,
    };
    let colors = ColorChoices {
        note: Some(None),
        ..ColorChoices::default()
    };
    let menu = Menu::map(&colors, Some(note), None, false, 0.0, 0.0, 800.0, 600.0, &m);
    let actions = shown_actions(&menu);
    for theme in BorderTheme::ALL {
        assert!(
            actions.contains(&MenuAction::NoteBorder(theme)),
            "the note menu offers {theme:?}"
        );
    }
    // The group's menu (shown when nothing else is under the
    // pointer) offers its own, with its current one marked.
    let colors = ColorChoices {
        group: Some(None),
        group_kind: Some(GroupKind::Freeform),
        group_border: Some(Some(BorderTheme::Square)),
        ..ColorChoices::default()
    };
    let menu = Menu::map(&colors, None, None, false, 0.0, 0.0, 800.0, 600.0, &m);
    let actions = shown_actions(&menu);
    for theme in BorderTheme::ALL {
        assert!(
            actions.contains(&MenuAction::GroupBorder(theme)),
            "the group menu offers {theme:?}"
        );
    }
    // The row marks the group's current theme in brackets, and offers
    // no way back to the default: a choice always sets the field.
    let Entry::Items(items) = &menu.entries[2] else {
        panic!("the third row is the border row")
    };
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["Border:", "rounded", "[square]", "chamfer"]);
}

/// The commands `menu` shows, in order.
fn shown_actions(menu: &Menu) -> Vec<MenuAction> {
    (0..menu.commands().count())
        .filter_map(|i| menu.action(i))
        .collect()
}

/// The map's menu on a note, with its color row.
fn note_menu(m: &Metrics) -> Menu {
    let colors = ColorChoices {
        note: Some(None),
        ..ColorChoices::default()
    };
    let note = MapNote {
        title: "A",
        pinned: false,
        border: None,
        resized: false,
    };
    let sizes = Some((30.0, Some(80.0)));
    Menu::map(&colors, Some(note), sizes, false, 0.0, 0.0, 800.0, 700.0, m)
}

#[test]
fn typing_in_a_menu_finds_its_commands_and_those_of_the_background() {
    let m = metrics();
    let mut menu = note_menu(&m);
    assert!(shown_actions(&menu).contains(&MenuAction::Settings));
    menu.type_text("set", &m);
    assert_eq!(
        menu.hovered(),
        Some(MenuAction::Settings),
        "found and chosen"
    );
    assert!(!shown_actions(&menu).contains(&MenuAction::Pin));
    // The line typed comes first, then what it finds.
    assert!(matches!(&menu.entries[0], Entry::Items(items) if items[0].label == "set"));
    // A color by its name, in the row it is in.
    menu.clear_filter(&m);
    menu.type_text("purple", &m);
    assert_eq!(menu.hovered(), Some(MenuAction::NoteColor(Some(6))));
    // Words in any order; a key finds its command.
    menu.clear_filter(&m);
    menu.type_text("width 40", &m);
    assert_eq!(menu.hovered(), Some(MenuAction::NoteWidth(40)));
    menu.clear_filter(&m);
    menu.type_text("ctrl+o", &m);
    assert_eq!(menu.hovered(), Some(MenuAction::Open));
    // Nothing found: nothing to run.
    menu.type_text("zzz", &m);
    assert_eq!(menu.hovered(), None);
    assert!(menu.backspace(&m));
    assert_eq!(menu.filter, "ctrl+ozz");
    assert!(menu.clear_filter(&m));
    assert!(!menu.clear_filter(&m), "nothing typed");
    assert!(!menu.backspace(&m));
    assert_eq!(shown_actions(&menu)[0], MenuAction::NoteColor(None));
}

#[test]
fn keys_choose_by_row_and_along_it() {
    let m = metrics();
    let mut menu = note_menu(&m);
    menu.select_first();
    assert_eq!(menu.hovered(), Some(MenuAction::NoteColor(None)));
    menu.move_items(2, false);
    assert_eq!(menu.hovered(), Some(MenuAction::NoteColor(Some(2))));
    menu.move_items(10, false);
    assert_eq!(
        menu.hovered(),
        Some(MenuAction::NoteColor(Some(2))),
        "Left and Right stay in the row"
    );
    menu.move_rows(1);
    assert_eq!(
        menu.hovered(),
        Some(MenuAction::NoteBorder(BorderTheme::Chamfer)),
        "as far along as it goes"
    );
    menu.move_rows(1);
    assert_eq!(menu.hovered(), Some(MenuAction::Pin));
    menu.move_rows(1);
    assert_eq!(menu.hovered(), Some(MenuAction::ResizeNote));
    menu.move_rows(1);
    assert_eq!(menu.hovered(), Some(MenuAction::DeleteNote));
    menu.move_rows(5);
    assert_eq!(menu.hovered(), None, "the Map row runs nothing itself");
    assert_eq!(menu.chosen_sub(), Some(0), "stops at the last");
    menu.move_items(1, true);
    assert_eq!(
        menu.hovered(),
        Some(MenuAction::NoteColor(None)),
        "Tab goes round"
    );
    menu.move_items(-1, true);
    menu.move_items(-1, true);
    assert_eq!(
        menu.hovered(),
        Some(MenuAction::Settings),
        "wraps to the settings row"
    );
    // The pointer takes over once it moves, not before.
    let x = menu.rect.x + 20.0;
    let y = entry_y(&menu, 0, &m);
    menu.point(x, y, &m);
    assert!(menu.point(x + 1.0, y, &m));
    assert_eq!(
        menu.hovered(),
        Some(MenuAction::NoteColor(None)),
        "the pointer takes over"
    );
}

/// The map's menu on a note in a group.
fn note_in_group_menu(m: &Metrics) -> Menu {
    let colors = ColorChoices {
        note: Some(None),
        group: Some(Some("4".into())),
        group_kind: Some(GroupKind::Column),
        ..ColorChoices::default()
    };
    let note = MapNote {
        title: "A",
        pinned: false,
        border: None,
        resized: false,
    };
    Menu::map(
        &colors,
        Some(note),
        None,
        true,
        100.0,
        50.0,
        800.0,
        600.0,
        m,
    )
}

/// The row of `menu` running `action`.
fn row_of(menu: &Menu, action: MenuAction) -> usize {
    menu.entries
        .iter()
        .position(|e| matches!(e, Entry::Items(i) if i.iter().any(|i| i.action == action)))
        .unwrap()
}

#[test]
fn reset_sits_beside_resize_only_for_a_resized_note() {
    let m = metrics();
    let colors = ColorChoices {
        note: Some(None),
        ..ColorChoices::default()
    };
    let menu = |resized| {
        let note = MapNote {
            title: "A",
            pinned: false,
            border: None,
            resized,
        };
        Menu::map(
            &colors,
            Some(note),
            None,
            true,
            100.0,
            50.0,
            800.0,
            600.0,
            &m,
        )
    };
    let plain = menu(false);
    assert!(!shown_actions(&plain).contains(&MenuAction::ResetSize));
    let resized = menu(true);
    assert!(shown_actions(&resized).contains(&MenuAction::ResetSize));
    assert_eq!(
        row_of(&resized, MenuAction::ResetSize),
        row_of(&resized, MenuAction::ResizeNote),
        "on Resize's row"
    );
}

#[test]
fn a_note_in_a_group_has_the_group_and_the_map_as_submenus_beside_it() {
    let m = metrics();
    let mut menu = note_in_group_menu(&m);
    assert_eq!(
        shown_actions(&menu),
        [
            MenuAction::NoteColor(None),
            MenuAction::NoteColor(Some(1)),
            MenuAction::NoteColor(Some(2)),
            MenuAction::NoteColor(Some(3)),
            MenuAction::NoteColor(Some(4)),
            MenuAction::NoteColor(Some(5)),
            MenuAction::NoteColor(Some(6)),
            MenuAction::NoteBorder(BorderTheme::Rounded),
            MenuAction::NoteBorder(BorderTheme::Square),
            MenuAction::NoteBorder(BorderTheme::Chamfer),
            MenuAction::Pin,
            MenuAction::ResizeNote,
            MenuAction::DeleteNote,
            MenuAction::NewCanvas,
            MenuAction::LinkCanvas,
            MenuAction::Settings,
            MenuAction::Submenu(0),
            MenuAction::Submenu(1),
        ]
    );
    let labels: Vec<_> = menu
        .commands()
        .filter(|(_, i, _)| matches!(i.action, MenuAction::Submenu(_)))
        .map(|(_, i, _)| (i.label.clone(), i.hint.clone()))
        .collect();
    assert_eq!(
        labels,
        [
            ("Group".to_owned(), "\u{203a}".to_owned()),
            ("Map".to_owned(), "\u{203a}".to_owned()),
        ]
    );
    // Hovering a submenu's row expands it beside the menu, at its row.
    let x = menu.rect.x + 20.0;
    let group_row = row_of(&menu, MenuAction::Submenu(0));
    menu.point(x, entry_y(&menu, 0, &m), &m);
    menu.point(x, entry_y(&menu, group_row, &m), &m);
    assert_eq!(menu.open, Some(0));
    let sub = menu.subs[0].rect;
    assert!((sub.x - menu.rect.right()).abs() <= border_width(&m) + 0.5);
    assert!(
        (sub.y - (entry_y(&menu, group_row, &m) - m.line_height() / 2.0)).abs() < m.line_height()
    );
    assert_eq!(menu.hovered(), None, "the row runs nothing");
    // Its commands are chosen and clicked there.
    let delete = row_of(&menu.subs[0], MenuAction::DeleteGroup);
    let (sx, sy) = (sub.x + 20.0, entry_y(&menu.subs[0], delete, &m));
    menu.point(sx, sy, &m);
    assert_eq!(menu.hovered(), Some(MenuAction::DeleteGroup));
    assert_eq!(menu.click(sx, sy, &m), Click::Run(MenuAction::DeleteGroup));
    // Another of the menu's own rows folds it.
    menu.point(x, entry_y(&menu, row_of(&menu, MenuAction::Pin), &m), &m);
    assert_eq!(menu.open, None);
    assert_eq!(menu.hovered(), Some(MenuAction::Pin));
    // A click on a submenu's row expands it; outside closes.
    let map_row = row_of(&menu, MenuAction::Submenu(1));
    assert_eq!(menu.click(x, entry_y(&menu, map_row, &m), &m), Click::Stay);
    assert_eq!(menu.open, Some(1));
    assert_eq!(menu.click(790.0, 590.0, &m), Click::Close);
}

#[test]
fn keys_go_into_a_submenu_and_back() {
    let m = metrics();
    let mut menu = note_in_group_menu(&m);
    menu.select_first();
    // Color, border, Pin, Resize, Delete, Canvas, Settings, Group ›.
    menu.move_rows(7);
    assert_eq!(menu.chosen_sub(), Some(0));
    menu.right();
    assert_eq!((menu.open, menu.in_sub), (Some(0), true));
    assert_eq!(menu.hovered(), Some(MenuAction::GroupColor(None)));
    menu.right();
    assert_eq!(menu.hovered(), Some(MenuAction::GroupColor(Some(1))));
    menu.move_rows(1);
    assert_eq!(
        menu.hovered(),
        Some(MenuAction::GroupKind(GroupKind::Row)),
        "the kind row follows the color row, as far along"
    );
    menu.move_rows(1);
    assert_eq!(
        menu.hovered(),
        Some(MenuAction::GroupBorder(BorderTheme::Square)),
        "then the border row"
    );
    menu.move_rows(1);
    assert_eq!(menu.hovered(), Some(MenuAction::GroupLabel));
    menu.left();
    assert_eq!(menu.open, None, "Left at a row's start goes back");
    assert_eq!(menu.chosen_sub(), Some(0));
    // Enter goes in too; Esc's part is to fold it.
    assert_eq!(menu.enter(), None);
    assert!(menu.in_sub);
    menu.move_rows(5);
    assert_eq!(menu.hovered(), Some(MenuAction::ResizeGroup));
    menu.move_rows(1);
    assert_eq!(menu.enter(), Some(MenuAction::DeleteGroup));
    assert!(menu.close_sub());
    assert!(!menu.close_sub());
    // Typing finds every level's commands, not the submenu rows.
    menu.type_text("settings", &m);
    assert_eq!(menu.hovered(), Some(MenuAction::Settings));
    menu.clear_filter(&m);
    menu.type_text("group name", &m);
    assert_eq!(menu.hovered(), Some(MenuAction::GroupLabel));
    menu.clear_filter(&m);
    menu.type_text("map", &m);
    assert!(!shown_actions(&menu).contains(&MenuAction::Submenu(1)));
}

#[test]
fn a_submenu_with_no_room_on_the_right_opens_on_the_left() {
    let m = metrics();
    let colors = ColorChoices {
        note: Some(None),
        ..ColorChoices::default()
    };
    let mut menu = Menu::map(&colors, None, None, false, 790.0, 10.0, 800.0, 600.0, &m);
    menu.open_sub(0, false);
    let sub = menu.subs[0].rect;
    assert!(
        sub.right() <= menu.rect.x + border_width(&m) + 0.5,
        "{sub:?}"
    );
    // A menu on the background has no submenus.
    let background = Menu::map(
        &ColorChoices::default(),
        None,
        None,
        false,
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    assert!(background.subs.is_empty());
}

#[test]
fn a_choice_row_centres_its_choices_after_the_title_with_bars_between() {
    let m = metrics();
    let menu = Menu::map(
        &ColorChoices::default(),
        None,
        None,
        false,
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    let shrink = menu
        .entries
        .iter()
        .position(|e| matches!(e, Entry::Items(items) if headed_choices(items) && items[0].label.starts_with("Canvas:")))
        .expect("the map menu has a Canvas: row");
    let cmds: Vec<_> = menu
        .commands()
        .filter(|(row, _, _)| *row == shrink)
        .collect();
    assert_eq!(cmds.len(), 3, "the title and the two choices");
    assert_eq!(cmds[0].2, 0..7, "the dim title first");
    let opts = 3 + ROW_BAR.len() + 4; // "New | Link"
    let after = menu.columns.saturating_sub(7 + 1);
    assert_eq!(
        cmds[1].2.start,
        7 + 1 + after.saturating_sub(opts) / 2,
        "the choices centred in the space after the title"
    );
    assert_eq!(
        cmds[2].2.start - cmds[1].2.end,
        ROW_BAR.len(),
        "a bar between the choices"
    );
}

#[test]
fn the_palette_lists_every_command_a_row_with_its_key() {
    let m = metrics();
    let palette = Menu::palette(note_menu(&m), &m);
    let actions = shown_actions(&palette);
    for action in [
        MenuAction::Pin,
        MenuAction::DeleteNote,
        MenuAction::NewNote,
        MenuAction::Index,
        MenuAction::Settings,
        MenuAction::Help,
    ] {
        assert!(actions.contains(&action), "{action:?}");
    }
    assert_eq!(palette.hovered(), Some(MenuAction::NoteColor(None)));
    // Commands that shared a row have one each, and show their keys.
    let row_of = |action: MenuAction| {
        palette.entries.iter().find_map(|e| match e {
            Entry::Items(items) if items.iter().any(|i| i.action == action) => Some(items),
            _ => None,
        })
    };
    let new_note = row_of(MenuAction::NewNote).unwrap();
    assert_eq!(new_note.len(), 1);
    assert_eq!(new_note[0].hint, "Ctrl+N");
    assert_eq!(row_of(MenuAction::NoteColor(Some(3))).unwrap().len(), 7);
    // Centred at the top, with a line to type into first.
    assert_eq!(palette.rect.y, m.px(PICKER_TOP));
    assert!((palette.rect.x + palette.rect.w / 2.0 - 400.0).abs() <= 1.0);
    assert!(matches!(&palette.entries[0], Entry::Items(i) if i[0].label.is_empty()));
    let mut typed = palette;
    typed.type_text("del", &m);
    assert_eq!(typed.hovered(), Some(MenuAction::DeleteNote));
    typed.clear_filter(&m);
    assert_eq!(typed.hovered(), Some(MenuAction::NoteColor(None)));
}

#[test]
fn the_map_background_menu_offers_six_note_widths_and_heights() {
    let m = metrics();
    let none = ColorChoices::default();
    let menu = Menu::map(
        &none,
        None,
        Some((30.0, Some(80.0))),
        false,
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    let row = |label: &str| {
        let index = menu
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Items(i) if i[0].label.trim_end() == label))
            .unwrap();
        let Entry::Items(items) = &menu.entries[index] else {
            unreachable!()
        };
        let labels: Vec<_> = items.iter().map(|i| i.label.as_str()).collect();
        (index, labels)
    };
    let (width_row, widths) = row("Width:");
    assert_eq!(widths, ["Width: ", "20", "25", "[30]", "40", "50", "60"]);
    let (height_row, heights) = row("Height:");
    assert_eq!(heights, ["Height:", "50", "60", "70", "[80]", "90", "100"]);
    // "Height: 50 60 70 [80]": a space between choices; 80 starts at
    // column 18, its bracket at 17.
    let at_col = |col: f32| menu.rect.x + m.px(MENU_PAD_X) + col * m.advance();
    let pick = |col: f32, row: usize| {
        let item = menu.item_at(at_col(col), entry_y(&menu, row, &m), &m);
        item.and_then(|i| menu.action(i))
    };
    assert_eq!(pick(18.5, height_row), Some(MenuAction::NoteHeight(80)));
    assert_eq!(pick(8.5, width_row), Some(MenuAction::NoteWidth(20)));
    assert_eq!(pick(2.0, width_row), None, "the label is not a command");
    let note = MapNote {
        title: "A",
        pinned: false,
        border: None,
        resized: false,
    };
    let on_note = Menu::map(&none, Some(note), None, false, 0.0, 0.0, 800.0, 600.0, &m);
    let sizes = (0..on_note.commands().count())
        .filter_map(|i| on_note.action(i))
        .any(|a| matches!(a, MenuAction::NoteWidth(_) | MenuAction::NoteHeight(_)));
    assert!(!sizes, "only on the background");
    let overview = Menu::map(
        &none,
        None,
        Some((30.0, None)),
        true,
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    let actions: Vec<_> = (0..overview.commands().count())
        .filter_map(|i| overview.action(i))
        .collect();
    assert!(actions.contains(&MenuAction::NoteWidth(30)));
    assert!(
        !actions
            .iter()
            .any(|a| matches!(a, MenuAction::NoteHeight(_))),
        "no height row in the overview"
    );
}

#[test]
fn the_overview_menu_adds_groups_and_a_groups_background_colors_or_deletes_it() {
    let m = metrics();
    let actions = |menu: &Menu| -> Vec<_> {
        (0..menu.commands().count())
            .filter_map(|i| menu.action(i))
            .collect()
    };
    let none = ColorChoices::default();
    let overview = Menu::map(
        &none,
        None,
        Some((30.0, None)),
        true,
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    assert_eq!(
        actions(&overview)[..6],
        [
            MenuAction::Index,
            MenuAction::Checklist,
            MenuAction::NewNote,
            MenuAction::NewLogNote,
            MenuAction::NewFileNote,
            MenuAction::AddGroup,
        ]
    );
    let full = Menu::map(
        &none,
        None,
        Some((30.0, Some(80.0))),
        false,
        0.0,
        0.0,
        800.0,
        600.0,
        &m,
    );
    assert!(
        !actions(&full).contains(&MenuAction::AddGroup),
        "the overview only"
    );
    let in_group = ColorChoices {
        group: Some(Some("2".into())),
        group_kind: Some(GroupKind::Row),
        ..ColorChoices::default()
    };
    let menu = Menu::map(&in_group, None, None, true, 0.0, 0.0, 800.0, 600.0, &m);
    let offered = actions(&menu);
    assert!(offered.contains(&MenuAction::GroupColor(Some(2))));
    assert!(offered.contains(&MenuAction::DeleteGroup));
    assert!(offered.contains(&MenuAction::GroupBackground));
    assert!(offered.contains(&MenuAction::GroupLabel));
    assert!(offered.contains(&MenuAction::ResizeGroup));
    for kind in GroupKind::ALL {
        assert!(
            offered.contains(&MenuAction::GroupKind(kind)),
            "the kind row offers {kind:?}"
        );
    }
    // The kind row marks the current kind in brackets.
    let kind_row = menu
        .entries
        .iter()
        .find_map(|e| match e {
            Entry::Items(items)
                if items
                    .iter()
                    .any(|i| i.action == MenuAction::GroupKind(GroupKind::Row)) =>
            {
                Some(items)
            }
            _ => None,
        })
        .unwrap();
    let labels: Vec<_> = kind_row.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["Kind:", "freeform", "[row]", "column", "stack"]);
    assert!(!actions(&full).contains(&MenuAction::DeleteGroup));
    assert!(!actions(&full).contains(&MenuAction::GroupBackground));
}

#[test]
fn color_rows_recolor_the_note_and_link_the_menu_was_opened_on() {
    let m = metrics();
    let colors = ColorChoices {
        note: Some(Some("3".into())),
        link: Some(None),
        group: None,
        group_kind: None,
        group_border: None,
        unlink: false,
        scratch_shown: false,
        on_scratch: false,
        scratch_group: false,
        links_hidden: false,
    };
    let colored = MenuSpec { colors, ..spec() };
    let menu = Menu::new(&colored, 0.0, 0.0, 800.0, 600.0, &m);
    let row = |action: &MenuAction| {
        menu.entries
            .iter()
            .position(
                |e| matches!(e, Entry::Items(i) if i.iter().any(|item| &item.action == action)),
            )
            .unwrap()
    };
    let (note, link) = (
        row(&MenuAction::NoteColor(None)),
        row(&MenuAction::LinkColor(None)),
    );
    let Entry::Items(items) = &menu.entries[note] else {
        unreachable!()
    };
    let current: Vec<_> = items.iter().filter_map(|i| i.swatch).collect();
    assert_eq!(current.len(), 6);
    assert!(
        current[2].current && !current[0].current,
        "preset 3 is marked"
    );
    assert_eq!(items[0].label, "no color", "the note has a color");
    // "none" starts in the row's first column, lined up with the
    // commands of the other rows; then a swatch of two columns every
    // three, so the third swatch starts at column 11.
    let at_col = |col: f32| menu.rect.x + m.px(MENU_PAD_X) + col * m.advance();
    let first = menu.item_at(at_col(0.0), entry_y(&menu, note, &m), &m);
    assert_eq!(
        first.and_then(|i| menu.action(i)),
        Some(MenuAction::NoteColor(None)),
        "\"none\" is in the first column"
    );
    let third = menu.item_at(at_col(15.0), entry_y(&menu, note, &m), &m);
    assert_eq!(
        third.and_then(|i| menu.action(i)),
        Some(MenuAction::NoteColor(Some(3)))
    );
    let none = menu.item_at(at_col(1.0), entry_y(&menu, link, &m), &m);
    assert_eq!(
        none.and_then(|i| menu.action(i)),
        Some(MenuAction::LinkColor(None))
    );
    let plain = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
    let has_colors = (0..plain.commands().count())
        .filter_map(|i| plain.action(i))
        .any(|a| matches!(a, MenuAction::NoteColor(_) | MenuAction::LinkColor(_)));
    assert!(!has_colors, "nothing to recolor, no rows");
}

#[test]
fn menu_moves_to_stay_inside_the_window() {
    let m = metrics();
    let menu = Menu::new(&spec(), 790.0, 590.0, 800.0, 600.0, &m);
    assert!(menu.rect.x + menu.rect.w <= 800.0);
    assert!(menu.rect.y + menu.rect.h <= 600.0);
    assert!(menu.rect.x >= 0.0 && menu.rect.y >= 0.0);
}

/// A picker in two columns: "a" with 3 entries, "b" with 12.
fn columns_picker() -> Picker {
    let a = (0..3).map(|i| PickItem::plain(format!("a{i}")).in_group("a"));
    // Four rows longer than the list shows, so it scrolls by four.
    let b = (0..PICKER_ROWS + 4).map(|i| PickItem::plain(format!("b{i}")).in_group("b"));
    Picker::new("", a.chain(b).collect(), true, "").in_columns()
}

#[test]
fn a_picker_in_columns_lists_each_group_under_its_name() {
    let picker = columns_picker();
    let columns = picker.column_lists();
    let names: Vec<_> = columns.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(columns[0].1.len(), 3);
    assert_eq!(picker.row_count(), PICKER_ROWS + 4, "the longest column");
    assert_eq!(picker.row_of(4), 1, "b1 is on the second row");
}

#[test]
fn a_pickers_switch_sits_under_the_field_and_suffixes_its_groups() {
    let m = metrics();
    let (w, h) = (1000.0, 800.0);
    let plain = columns_picker();
    let mut picker = columns_picker().with_switch(["Light", "Dark"], ["_l", "_d"], &["b"]);
    let ((field, list), (_, plain_list)) = (picker.rects(w, h, &m), plain.rects(w, h, &m));
    assert!(list.y > plain_list.y, "the list moves down for the switch");
    let (row, start) = picker.switch_rect(w, h, &m).unwrap();
    assert!(row.y >= field.y + field.h - 1.0 && row.y + row.h <= list.y + 1.0);
    let middle = row.y + row.h / 2.0;
    let text_w = "Light | Dark".len() as f32 * m.advance();
    assert_eq!(
        start,
        field.x + m.px(PICKER_PAD),
        "left aligned with the field's text"
    );
    assert_eq!(
        picker.switch_at(start + m.advance(), middle, w, h, &m),
        Some(0)
    );
    let dark = start + text_w - m.advance();
    assert_eq!(picker.switch_at(dark, middle, w, h, &m), Some(1));
    assert!(picker.contains(dark, middle, w, h, &m));
    assert_eq!(picker.switch_at(dark, field.y + 2.0, w, h, &m), None);
    assert_eq!(picker.value_at(0).as_deref(), Some("a0"), "not its group");
    assert_eq!(picker.value_at(3).as_deref(), Some("b0_l"));
    picker.set_switch(1);
    assert_eq!(picker.value_at(3).as_deref(), Some("b0_d"));
    let picker = columns_picker()
        .with_switch(["Light", "Dark"], ["_l", "_d"], &["b"])
        .with_value("b2_d");
    assert_eq!((picker.switch_on(), picker.text()), (Some(1), "b2"));
}

#[test]
fn a_picker_in_columns_scrolls_them_all_and_hits_by_column() {
    let m = metrics();
    let (w, h) = (1000.0, 800.0);
    let mut picker = columns_picker();
    let (_, list) = picker.rects(w, h, &m);
    let column_w = picker.column_width(&m, list.w);
    let row_h = Picker::row_height(&m);
    // The first entry row, under the names.
    let y = list.y + m.px(MENU_PAD_Y) + row_h * 1.5;
    let in_column = |c: f32| list.x + m.px(PICKER_PAD) + column_w * (c + 0.5);
    let label = |p: &Picker, i: Option<usize>| i.and_then(|i| p.value_at(i));
    let hit = |p: &Picker, c: f32| label(p, p.item_at(in_column(c), y, w, h, &m));
    assert_eq!(hit(&picker, 0.0).as_deref(), Some("a0"));
    assert_eq!(hit(&picker, 1.0).as_deref(), Some("b0"));
    picker.scroll_by(2);
    assert_eq!(hit(&picker, 1.0).as_deref(), Some("b2"), "scrolled");
    assert_eq!(hit(&picker, 0.0).as_deref(), Some("a2"), "together");
    picker.scroll_by(100);
    assert_eq!(
        hit(&picker, 1.0).as_deref(),
        Some("b4"),
        "to the longest's end"
    );
    assert_eq!(hit(&picker, 0.0), None, "the short column has run out");
}

#[test]
fn moving_down_a_picker_in_columns_keeps_the_selection_in_view() {
    let mut picker = columns_picker().with_value("b11");
    assert_eq!(picker.choice().as_deref(), Some("b11"));
    assert!(picker.scroll + PICKER_ROWS > 11, "its row shown");
    for _ in 0..14 {
        picker.apply(EditCommand::Move(Motion::Up));
    }
    assert_eq!(picker.choice().as_deref(), Some("a0"));
    assert_eq!(picker.scroll, 0);
}

fn fonts_picker() -> Picker {
    let items = [
        "DejaVu Sans Mono",
        "Hack",
        "JetBrains Mono",
        "Liberation Mono",
    ]
    .into_iter()
    .map(PickItem::plain)
    .collect();
    Picker::new("choose the font", items, false, "No matching fonts")
}

fn labels(picker: &Picker) -> Vec<String> {
    picker.matches().map(|i| i.label.clone()).collect()
}

#[test]
fn picker_filters_as_you_type_and_tab_completes() {
    let mut picker = fonts_picker();
    assert_eq!(labels(&picker).len(), 4);
    picker.insert("jbm");
    assert_eq!(labels(&picker), ["JetBrains Mono"]);
    picker.complete();
    assert_eq!(picker.text(), "JetBrains Mono");
    assert_eq!(picker.choice().as_deref(), Some("JetBrains Mono"));
}

#[test]
fn picker_selection_moves_and_enter_picks_it() {
    let mut picker = fonts_picker();
    picker.insert("mono");
    let ranked = labels(&picker);
    assert_eq!(picker.choice(), Some(ranked[0].clone()), "top by default");
    picker.apply(EditCommand::Move(Motion::Down));
    assert_eq!(picker.choice(), Some(ranked[1].clone()));
    picker.apply(EditCommand::Move(Motion::Up));
    picker.apply(EditCommand::Move(Motion::Up));
    assert_eq!(picker.choice(), Some(ranked[0].clone()));
    picker.insert("zzz");
    assert_eq!(picker.choice(), None, "nothing matches");
}

#[test]
fn free_text_picker_takes_typed_text_unless_a_suggestion_is_picked() {
    let items = vec![PickItem::plain("Rust"), PickItem::plain("Rustaceans")];
    let mut picker = Picker::new("Note:", items, true, "");
    picker.insert("rus");
    assert_eq!(picker.choice().as_deref(), Some("rus"));
    picker.apply(EditCommand::Move(Motion::Down));
    assert_eq!(picker.choice().as_deref(), Some("Rust"));
    picker.apply(EditCommand::Move(Motion::Up));
    assert_eq!(picker.choice().as_deref(), Some("rus"));
    picker.insert("t");
    assert_eq!(picker.choice().as_deref(), Some("Rust"), "list's spelling");
    let mut empty = Picker::new("Note:", Vec::new(), true, "");
    assert_eq!(empty.choice(), None);
    assert_eq!(
        empty.pick(),
        Some(Choice::New(String::new())),
        "Enter alone"
    );
    empty.insert("New one\nignored");
    assert_eq!(empty.choice().as_deref(), Some("New one"));
}

#[test]
fn picks_tell_list_entries_from_new_text() {
    let items = vec![PickItem {
        label: "Rust".into(),
        value: "id-1".into(),
        group: "",
    }];
    let mut picker = Picker::new("", items, true, "");
    picker.insert("rust");
    assert_eq!(picker.pick(), Some(Choice::Item("id-1".into())));
    picker.insert("acean");
    assert_eq!(picker.pick(), Some(Choice::New("rustacean".into())));
}

#[test]
fn picker_list_scrolls_and_entries_are_clickable() {
    let m = metrics();
    let items: Vec<_> = (0..30)
        .map(|i| PickItem::plain(format!("item {i:02}")))
        .collect();
    let mut picker = Picker::new("pick one", items.clone(), false, "");
    let (w, h) = (800.0, 600.0);
    let (_, list) = picker.rects(w, h, &m);
    let first_row = list.y + m.px(MENU_PAD_Y) + 1.0;
    let x = list.x + 10.0;
    assert_eq!(picker.item_at(x, first_row, w, h, &m), Some(0));
    picker.scroll_by(5);
    assert_eq!(picker.item_at(x, first_row, w, h, &m), Some(5));
    assert_eq!(picker.value_at(5).as_deref(), Some("item 05"));
    picker.scroll_by(100);
    assert_eq!(
        picker.item_at(x, first_row, w, h, &m),
        Some(30 - PICKER_ROWS)
    );
    // Moving the selection keeps it in view.
    let mut picker = Picker::new("pick one", items, false, "");
    for _ in 0..20 {
        picker.apply(EditCommand::Move(Motion::Down));
    }
    assert_eq!(picker.scroll, 20 + 1 - PICKER_ROWS);
}

/// A list picker over three notes, payloads 1 to 3.
fn list_picker() -> ListPicker<u32> {
    ListPicker::new(
        "pick one",
        vec![
            ListItem::new("Rust notes", 1),
            ListItem::new("Shopping list", 2),
            ListItem::new("Rustaceans", 3),
        ],
    )
}

#[test]
fn a_list_picker_filters_fuzzily_best_first_and_lists_all_when_empty() {
    let mut picker = list_picker();
    assert_eq!(
        picker.labels(),
        ["Rust notes", "Shopping list", "Rustaceans"]
    );
    assert_eq!(picker.text(), "");
    assert_eq!(
        picker.key(ListKey::Edit(EditCommand::Insert("rust".into()))),
        ListOutcome::Stay
    );
    assert_eq!(picker.labels(), ["Rust notes", "Rustaceans"]);
    assert_eq!(picker.selected(), Some(("Rust notes", &1)));
    // Refined: only one left; nothing matching: Enter chooses nothing.
    picker.key(ListKey::Edit(EditCommand::Insert("acean".into())));
    assert_eq!(picker.labels(), ["Rustaceans"]);
    picker.key(ListKey::Edit(EditCommand::Insert("zzz".into())));
    assert_eq!(picker.labels(), Vec::<&str>::new());
    assert_eq!(picker.key(ListKey::Enter), ListOutcome::Stay);
    assert_eq!(picker.selected(), None);
    // Clearing the field restores the list, highlight back at the top.
    picker.key(ListKey::Edit(EditCommand::SelectAll));
    picker.key(ListKey::Edit(EditCommand::Backspace));
    assert_eq!(picker.text(), "");
    assert_eq!(
        picker.labels(),
        ["Rust notes", "Shopping list", "Rustaceans"]
    );
    assert_eq!(picker.selected(), Some(("Rust notes", &1)));
}

#[test]
fn a_list_picker_paste_keeps_only_the_first_line() {
    let mut picker = list_picker();
    picker.insert("shop\nignored");
    assert_eq!(picker.text(), "shop");
    assert_eq!(picker.labels(), ["Shopping list"]);
}

#[test]
fn a_list_picker_highlight_wraps_at_both_ends() {
    let mut picker = list_picker();
    assert_eq!(picker.selected(), Some(("Rust notes", &1)));
    picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
    picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
    assert_eq!(picker.selected(), Some(("Rustaceans", &3)));
    picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
    assert_eq!(picker.selected(), Some(("Rust notes", &1)), "wraps down");
    picker.key(ListKey::Edit(EditCommand::Move(Motion::Up)));
    assert_eq!(picker.selected(), Some(("Rustaceans", &3)), "wraps up");
    // With the list filtered to one entry, moving stays put.
    picker.key(ListKey::Edit(EditCommand::Insert("shop".into())));
    picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
    assert_eq!(picker.selected(), Some(("Shopping list", &2)));
    picker.key(ListKey::Edit(EditCommand::Move(Motion::Up)));
    assert_eq!(picker.selected(), Some(("Shopping list", &2)));
}

#[test]
fn a_list_picker_chooses_on_enter_and_closes_on_escape() {
    let mut picker = list_picker();
    picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
    assert_eq!(picker.key(ListKey::Enter), ListOutcome::Chosen(2));
    assert_eq!(picker.key(ListKey::Escape), ListOutcome::Closed);
    // Editing keys keep it open.
    let mut picker = list_picker();
    assert_eq!(
        picker.key(ListKey::Edit(EditCommand::Insert("s".into()))),
        ListOutcome::Stay
    );
    assert_eq!(
        picker.key(ListKey::Edit(EditCommand::Newline)),
        ListOutcome::Stay
    );
}

#[test]
fn a_list_picker_action_key_acts_on_the_highlighted_item_without_closing() {
    let mut picker = list_picker().with_action("Space toggles");
    picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
    assert_eq!(picker.key(ListKey::Action), ListOutcome::Action(2));
    // Still open, still on the same entry.
    assert_eq!(picker.selected(), Some(("Shopping list", &2)));
    assert_eq!(picker.key(ListKey::Enter), ListOutcome::Chosen(2));
    // Without an action key, the key does nothing.
    let mut plain = list_picker();
    assert_eq!(plain.key(ListKey::Action), ListOutcome::Stay);
}

#[test]
fn a_list_picker_lists_entries_are_clickable_and_scroll_with_the_highlight() {
    let m = crate::view::test_metrics();
    let items: Vec<_> = (0..30)
        .map(|i| ListItem::new(format!("item {i:02}"), i))
        .collect();
    let mut picker = ListPicker::new("pick one", items);
    let (w, h) = (800.0, 600.0);
    let (_, list) = picker.rects(w, h, &m);
    let first_row = list.y + m.px(MENU_PAD_Y) + 1.0;
    let x = list.x + 10.0;
    assert_eq!(picker.item_at(x, first_row, w, h, &m), Some(0));
    picker.scroll_by(5);
    assert_eq!(picker.item_at(x, first_row, w, h, &m), Some(5));
    picker.scroll_by(100);
    assert_eq!(
        picker.item_at(x, first_row, w, h, &m),
        Some(30 - PICKER_ROWS)
    );
    assert!(picker.contains(x, first_row, w, h, &m));
    assert!(!picker.contains(1.0, 1.0, w, h, &m));
    // Clicking an entry highlights it; moving the highlight keeps it in view.
    let mut picker = ListPicker::new(
        "pick one",
        (0..30)
            .map(|i| ListItem::new(format!("item {i:02}"), i))
            .collect(),
    );
    picker.select(3);
    assert_eq!(picker.selected(), Some(("item 03", &3)));
    for _ in 0..12 {
        picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
    }
    assert_eq!(picker.selected(), Some(("item 15", &15)));
    assert_eq!(picker.scroll, 15 + 1 - PICKER_ROWS);
}

#[test]
fn a_prefilled_picker_lists_everything_and_typing_replaces_the_value() {
    let mut picker = fonts_picker().with_value("Hack");
    assert_eq!(picker.text(), "Hack");
    assert_eq!(labels(&picker).len(), 4, "not filtered yet");
    assert_eq!(picker.choice().as_deref(), Some("Hack"));
    picker.apply(EditCommand::Insert("lib".into()));
    assert_eq!(picker.text(), "lib");
    assert_eq!(labels(&picker), ["Liberation Mono"]);
    let unknown = fonts_picker().with_value("Nope");
    assert_eq!(unknown.text(), "");
}

#[test]
fn menu_separators_are_dashed_border_lines_as_thick_as_the_border() {
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 2.0);
    let theme = Theme::default();
    let (w, h) = (800, 900);
    let mut pixels = vec![0; w * h];
    let menu = Menu::new(&spec(), 10.0, 10.0, w as f32, h as f32, &m);
    menu.draw(&mut Canvas::new(&mut pixels, w, h), &mut fonts, &m, &theme);
    let index = menu
        .entries
        .iter()
        .position(|e| matches!(e, Entry::Separator))
        .unwrap();
    let mid = entry_y(&menu, index, &m) as usize;
    let bw = border_width(&m) as usize;
    let r = menu.rect;
    let row = |y: usize| &pixels[y * w + r.x as usize + bw..y * w + (r.right() as usize - bw)];
    // The line's rows: border dashes with background between them.
    let lined: Vec<usize> = (mid - 4 * bw..mid + 4 * bw)
        .filter(|&y| row(y).contains(&theme.border.0))
        .collect();
    assert_eq!(lined.len(), bw, "as thick as the border");
    let line = row(lined[0]);
    assert!(line.contains(&theme.background.0), "dashed");
}

#[test]
fn overlays_draw_without_panicking_at_small_sizes() {
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let (w, h) = (120, 80);
    let mut pixels = vec![0; w * h];
    let mut canvas = Canvas::new(&mut pixels, w, h);
    let size = (w as f32, h as f32);
    let menu = Menu::new(&spec(), 50.0, 50.0, size.0, size.1, &m);
    menu.draw(&mut canvas, &mut fonts, &m, &theme);
    fonts_picker().draw(&mut canvas, &mut fonts, &m, &theme, size.0, size.1, true);
    list_picker().with_action("Space toggles").draw(
        &mut canvas,
        &mut fonts,
        &m,
        &theme,
        size.0,
        size.1,
        true,
    );
    draw_status(
        &mut canvas,
        &mut fonts,
        &m,
        &theme,
        "a long status message",
        size,
    );
    let mut dialog = Confirm::new(vec!["A question?".into()], "Yes");
    dialog.draw(&mut canvas, &mut fonts, &m, &theme, size);
    assert!(pixels.contains(&theme.background.0));
}

#[test]
fn confirm_dialog_answers_with_links() {
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let mut dialog = Confirm::new(vec!["Delete “Notes”?".into()], "Delete");
    assert_eq!(dialog.button_at(400.0, 300.0), None, "nothing drawn yet");
    let mut pixels = vec![0; 800 * 600];
    let theme = Theme::default();
    let mut canvas = Canvas::new(&mut pixels, 800, 600);
    dialog.draw(&mut canvas, &mut fonts, &m, &theme, (800.0, 600.0));
    assert!(pixels.contains(&theme.important.0), "Delete link");
    let centre = |button| {
        let (_, r) = dialog.links.iter().find(|(b, _)| *b == button).unwrap();
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    let (cx, cy) = centre(ConfirmButton::Confirm);
    assert_eq!(dialog.button_at(cx, cy), Some(ConfirmButton::Confirm));
    let (kx, ky) = centre(ConfirmButton::Cancel);
    assert_eq!(dialog.button_at(kx, ky), Some(ConfirmButton::Cancel));
    assert!(kx < cx, "Cancel comes first");
    assert_eq!(dialog.button_at(1.0, 1.0), None);
}

#[test]
fn a_confirm_dialog_may_have_a_middle_choice() {
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let mut dialog = Confirm::with_middle(
        vec!["The notes file changed on disk:".into()],
        "Reload",
        Some("Keep mine"),
    );
    let mut pixels = vec![0; 800 * 600];
    let theme = Theme::default();
    let mut canvas = Canvas::new(&mut pixels, 800, 600);
    dialog.draw(&mut canvas, &mut fonts, &m, &theme, (800.0, 600.0));
    let centre = |button| {
        let (_, r) = dialog.links.iter().find(|(b, _)| *b == button).unwrap();
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    let (rx, ry) = centre(ConfirmButton::Confirm);
    let (mx, my) = centre(ConfirmButton::Middle);
    let (kx, ky) = centre(ConfirmButton::Cancel);
    assert_eq!(dialog.button_at(rx, ry), Some(ConfirmButton::Confirm));
    assert_eq!(dialog.button_at(mx, my), Some(ConfirmButton::Middle));
    assert_eq!(dialog.button_at(kx, ky), Some(ConfirmButton::Cancel));
    assert!(kx < mx && mx < rx, "Cancel, Keep mine, Reload");
}

#[test]
fn delete_item_names_the_note() {
    let label = |title: Option<&str>| match delete_item(title) {
        Entry::Items(items) => (items[0].label.clone(), items[0].enabled),
        Entry::Separator => unreachable!(),
    };
    assert_eq!(
        label(Some("Rust")),
        ("Delete \u{201c}Rust\u{201d}…".into(), true)
    );
    assert_eq!(label(Some(" ")), ("Delete untitled note…".into(), true));
    assert_eq!(label(None), ("Delete note…".into(), false));
}

#[test]
fn the_map_menu_hides_and_shows_links() {
    let m = metrics();
    let label = |colors: &ColorChoices| {
        Menu::map(colors, None, None, false, 0.0, 0.0, 800.0, 600.0, &m)
            .commands()
            .find(|(_, i, _)| i.action == MenuAction::ToggleLinks)
            .map(|(_, i, _)| i.label.clone())
    };
    assert_eq!(
        label(&ColorChoices::default()).as_deref(),
        Some("Hide links")
    );
    let hidden = ColorChoices {
        links_hidden: true,
        ..ColorChoices::default()
    };
    assert_eq!(label(&hidden).as_deref(), Some("Show links"));
}
