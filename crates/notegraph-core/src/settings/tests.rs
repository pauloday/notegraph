use super::*;

fn parse(text: &str) -> Settings {
    Settings::parse(text, &Settings::default())
}

#[test]
fn default_file_parses_to_defaults_and_lists_every_setting() {
    let base = Settings {
        font_size: 30.0,
        font: "Hack".into(),
        info_size: Some(9.0),
        theme: Theme {
            text: Color(0x123456),
            ..Theme::default()
        },
        ..Settings::default()
    };
    let text = default_settings(Scope::File);
    assert_eq!(Settings::parse(&text, &base), Settings::default());
    for (name, _) in known_keys() {
        assert!(text.contains(&format!("{name}: ")), "{name} missing");
    }
    assert!(text.contains("info_style: italic\n"));
    let lines = classify(text.lines());
    let all: Vec<_> = lines.iter().flat_map(Line::settings).collect();
    assert_eq!(all.len(), known_keys().count(), "each once");
}

#[test]
fn reads_font_size_and_fonts() {
    assert_eq!(parse("font_size: 20").font_size, 20.0);
    assert_eq!(parse("font_size: 13.5").font_size, 13.5);
    assert_eq!(parse("font: JetBrains Mono  ").font, "JetBrains Mono");
    assert_eq!(parse("font: ").font, "");
    assert_eq!(parse("info_font: Hack").info_font, "Hack");
    assert_eq!(
        parse("scratch_file: ~/notes/scratch.canvas").scratch_file,
        "~/notes/scratch.canvas"
    );
}

#[test]
fn only_name_colon_lines_for_known_names_are_settings() {
    assert_eq!(parse("font_size = 20").font_size, 16.0);
    assert_eq!(parse(" font_size: 20").font_size, 16.0);
    let lines = classify(["text", "font_size: 2", "unknown: 1", "", "font_size: 3"]);
    assert_eq!(lines[0], Line::Comment);
    let s = lines[1].settings()[0];
    assert_eq!((s.value, s.value_start), ("2", 11));
    assert_eq!(lines[2], Line::Comment);
    assert_eq!(lines[3], Line::Comment);
    assert_eq!(lines[4], Line::Comment, "repeats are comments");
}

#[test]
fn invalid_or_partial_values_keep_the_previous_value() {
    let base = Settings {
        font_size: 18.0,
        ..Settings::default()
    };
    for text in [
        "font_size: ",
        "font_size: 2",
        "font_size: 1e9",
        "font_size: big",
        "font_size",
        "",
    ] {
        assert_eq!(Settings::parse(text, &base).font_size, 18.0, "{text:?}");
    }
}

#[test]
fn only_the_first_line_for_a_setting_counts() {
    assert_eq!(parse("font_size: 20\nfont_size: 30").font_size, 20.0);
}

#[test]
fn reads_colors() {
    let theme = parse("background: #000000\ntext: #abc\ninfo: 00ff00").theme;
    assert_eq!(theme.background, Color(0));
    assert_eq!(theme.text, Color(0xaabbcc));
    assert_eq!(theme.info, Color(0x00ff00));
    assert_eq!(parse("text: #12345").theme.text, Theme::default().text);
    assert_eq!(parse("text: #zzzzzz").theme.text, Theme::default().text);
}

#[test]
fn color_round_trips_through_hex() {
    assert_eq!(Color::parse(&Color(0x0a0b0c).hex()), Some(Color(0x0a0b0c)));
}

#[test]
fn reads_link_size_and_style() {
    assert_eq!(parse("info_size: 12").info_size, Some(12.0));
    assert_eq!(parse("info_size: ").info_size, None);
    let base = Settings {
        info_size: Some(20.0),
        ..Settings::default()
    };
    assert_eq!(Settings::parse("info_size: 1", &base).info_size, Some(20.0));
    let style = parse("info_style: Bold, underline").info_style;
    assert_eq!(
        style,
        TextStyle {
            bold: true,
            italic: false,
            underline: true
        }
    );
    assert_eq!(parse("info_style: plain").info_style, TextStyle::default());
    let default = Settings::default().info_style;
    assert_eq!(parse("info_style: bol").info_style, default);
    assert_eq!(parse("info_style: ").info_style, default);
    assert_eq!(TextStyle::parse(&style.to_string()), Some(style));
}

#[test]
fn comments_in_the_view_are_never_settings() {
    let text = default_settings(Scope::File);
    let settings = classify(text.lines())
        .iter()
        .map(|l| l.settings().len())
        .sum::<usize>();
    assert_eq!(settings, known_keys().count());
    assert!(!text.contains('$'));
    // A comment line that read as a setting would hide the real one.
    for line in text.lines().filter(|l| line_settings(l).is_empty()) {
        let first = line.split(':').next().unwrap_or_default();
        assert!(kind_of(first).is_none(), "comment line {line:?}");
    }
}

#[test]
fn every_texture_has_a_light_and_a_dark_version_by_name() {
    for texture in Wallpaper::ALL {
        for (lightness, suffix) in [(Lightness::Light, "_light"), (Lightness::Dark, "_dark")] {
            let toned = texture.toned(lightness);
            let name = format!("{}{suffix}", texture.name());
            assert_eq!(toned.name(), name);
            assert_eq!(Wallpaper::parse(&name), Some(toned));
            assert_eq!(toned.base(), texture);
            assert_eq!(toned.lightness(), Some(lightness));
        }
        assert_eq!(texture.lightness(), None);
    }
    let red = Wallpaper::parse("red").unwrap();
    assert_eq!(
        red.toned(Lightness::Dark),
        red,
        "a plain color has no versions"
    );
    assert_eq!(Wallpaper::parse("red_dark"), None);
    assert_eq!(Wallpaper::parse("arcs_dim"), None);
}

#[test]
fn the_color_names_include_the_theme_and_canvas_colors() {
    let colors: Vec<_> = Wallpaper::color_names().collect();
    assert!(colors.contains(&"info"));
    assert!(colors.contains(&"red"));
}

#[test]
fn a_choice_setting_cycles_through_its_names_by_click() {
    let kind = kind_of(SETTINGS_BG).unwrap();
    assert_eq!(kind.next("stipple").as_deref(), Some("weave"));
    assert_eq!(kind.next("arcs").as_deref(), Some("starfield"));
    assert!(kind.next("stipple").is_some());
    assert_eq!(kind.next("bitfield").as_deref(), Some("carbon"));
    assert_eq!(kind.next("carbon").as_deref(), Some("mesh"));
    assert_eq!(kind.next("pegboard").as_deref(), Some("fireball"));
    assert_eq!(kind.next("fireball").as_deref(), Some("shell"));
    assert_eq!(kind.next("shell").as_deref(), Some("rivers"));
    assert_eq!(kind.next("rivers").as_deref(), Some("brick"));
    assert_eq!(kind.next("text").as_deref(), Some("stipple"), "round again");
    assert_eq!(kind.next("junk").as_deref(), Some("stipple"));
    assert_eq!(Kind::Bool.next("true").as_deref(), Some("false"));
    assert_eq!(Kind::Number.next("3"), None);
    for wallpaper in Wallpaper::ALL {
        assert_eq!(Wallpaper::parse(&wallpaper.name()), Some(wallpaper));
    }
    for name in Wallpaper::NAMES {
        assert!(Wallpaper::parse(name).is_some(), "{name} does not parse");
    }
    let mut values = Values::new();
    values.insert(SETTINGS_BG.into(), "weave".into());
    let settings = Settings::from_values(&values, &Values::new());
    assert_eq!(settings.wallpaper, Wallpaper::Weave);
    values.insert(SETTINGS_BG.into(), "plaid".into());
    let settings = Settings::from_values(&values, &Values::new());
    assert_eq!(
        settings.wallpaper,
        Wallpaper::default(),
        "unknown names are ignored"
    );
    assert_eq!(Wallpaper::default(), Wallpaper::Starfield);
    for dropped in ["sandstone", "stone"] {
        values.insert(SETTINGS_BG.into(), dropped.into());
        let settings = Settings::from_values(&values, &Values::new());
        assert_eq!(settings.wallpaper, Wallpaper::Starfield, "a dropped one");
    }
}

#[test]
fn the_map_background_can_be_a_color_by_name_or_code() {
    let theme = Theme::default();
    let solid = |text: &str| match Wallpaper::parse(text) {
        Some(Wallpaper::Solid(fill)) => Some(fill.color(&theme)),
        _ => None,
    };
    assert_eq!(solid("surface"), Some(theme.surface));
    assert_eq!(solid(" text "), Some(theme.text));
    assert_eq!(solid("important"), Some(theme.important), "any color");
    assert_eq!(solid("orange"), Some(theme.canvas[1]));
    assert_eq!(solid("#102030"), Some(Color(0x102030)));
    assert_eq!(solid("102030"), Some(Color(0x102030)));
    assert_eq!(solid("#abc"), Some(Color(0xaabbcc)));
    assert_eq!(Wallpaper::parse("bad"), None, "a word, not a code");
    for text in ["surface", "#102030"] {
        assert_eq!(
            Wallpaper::parse(text).map(Wallpaper::name).as_deref(),
            Some(text)
        );
    }
    // The list offers only the plainest colors.
    let colors: Vec<_> = Wallpaper::NAMES
        .iter()
        .filter(|n| matches!(Wallpaper::parse(n), Some(Wallpaper::Solid(_))))
        .collect();
    assert_eq!(colors, [&"background", &"surface", &"text"]);
}

#[test]
fn the_view_shows_stored_values_and_defaults_for_the_rest() {
    let values: Values = serde_json::from_value(serde_json::json!({
        "font_size": 20,
        "dim_others": false,
        "info": "#123456",
        "info_size": 12.5,
        "unknown": [1],
    }))
    .unwrap();
    let text = view_text(Scope::File, &values, &Values::new());
    assert!(text.contains("\nfont_size: 20 "));
    assert!(text.contains("\ndim_others: false "), "{text}");
    assert!(text.contains("info_size: 12.5\n"));
    assert!(text.contains("\nfont:  "), "a default");
    let settings = Settings::from_values(&values, &Values::new());
    assert_eq!(settings.font_size, 20.0);
    assert!(!settings.dim_others);
    assert_eq!(settings.theme.info, Color(0x123456));
    assert_eq!(
        Settings::from_values(&Values::new(), &Values::new()),
        Settings::default()
    );
}

#[test]
fn store_keeps_only_what_differs_from_the_defaults() {
    let mut values: Values = serde_json::from_value(serde_json::json!({
        "font_size": 20,
        "other": "kept",
    }))
    .unwrap();
    let mut text = SettingsText::new(&default_settings(Scope::File));
    text.set_value(FONT_SIZE, "13.5");
    text.set_value(DIM_OTHERS, "false");
    text.set_value(FONT, "Hack");
    text.set_value(INFO_SIZE, "1x");
    let text = text.text();
    store(&text, &mut values, &Values::new());
    let expected = serde_json::json!({
        "font_size": 13.5,
        "dim_others": false,
        "font": "Hack",
        "info_size": "1x",
        "other": "kept",
    });
    assert_eq!(serde_json::Value::Object(values.clone()), expected);
    store(&default_settings(Scope::File), &mut values, &Values::new());
    assert_eq!(
        serde_json::Value::Object(values),
        serde_json::json!({"other": "kept"})
    );
}

#[test]
fn files_fall_back_to_the_users_defaults_then_the_built_in_ones() {
    let defaults: Values =
        serde_json::from_value(serde_json::json!({"font_size": 20, "border_width": 3})).unwrap();
    let file: Values = serde_json::from_value(serde_json::json!({"font_size": 12})).unwrap();
    let settings = Settings::from_values(&file, &defaults);
    assert_eq!(settings.font_size, 12.0, "the file's own");
    assert_eq!(settings.border_width, 3.0, "the user's default");
    assert!(settings.dim_others, "built in");

    // A file value equal to the user's default is not kept.
    let text = view_text(Scope::File, &file, &defaults).replace("font_size: 12", "font_size: 20");
    let mut stored = file.clone();
    store(&text, &mut stored, &defaults);
    assert!(stored.is_empty(), "{stored:?}");

    // The defaults view shows the defaults over the built-in values.
    let text = view_text(Scope::Defaults, &defaults, &Values::new());
    assert!(text.starts_with("notegraph default settings"));
    assert!(text.contains("\nborder_width: 3\n"));
}

#[test]
fn max_visible_sections_is_one_to_ten_with_default_two() {
    let base = Settings::default();
    assert_eq!(base.max_visible_sections, 2, "built-in default");
    let n = |v: &str| {
        Settings::parse(&format!("max_visible_sections: {v}"), &base).max_visible_sections
    };
    assert_eq!(n("5"), 5);
    assert_eq!(n("1"), 1);
    assert_eq!(n("0"), 2, "too few: kept");
    assert_eq!(n("11"), 2, "too many: kept");
    assert!(
        view_text(Scope::File, &Values::new(), &Values::new()).contains("max_visible_sections: 2")
    );
}

#[test]
fn border_width_is_one_to_eight_pixels() {
    let base = Settings::default();
    let width = |v: &str| Settings::parse(&format!("border_width: {v}"), &base).border_width;
    assert_eq!(width("4"), 4.0);
    assert_eq!(width("0"), 2.0, "too thin: kept");
    assert_eq!(width("9"), 2.0, "too thick: kept");
}

#[test]
fn border_themes_parse_and_display_round_trip() {
    assert_eq!(BorderTheme::default(), BorderTheme::Rounded);
    for theme in BorderTheme::ALL {
        assert_eq!(BorderTheme::parse(theme.name()), Some(theme));
        assert_eq!(BorderTheme::parse(&theme.to_string()), Some(theme));
    }
    assert_eq!(BorderTheme::parse(" spiffy "), None);
    assert_eq!(
        BorderTheme::parse("fancy"),
        Some(BorderTheme::Chamfer),
        "the chamfer's old name still reads"
    );
    assert_eq!(BorderTheme::Chamfer.name(), "chamfer");
    assert_eq!(BorderTheme::parse(""), None);
    assert_eq!(BorderTheme::NAMES.len(), BorderTheme::ALL.len());
}

#[test]
fn there_is_no_chrome_border_setting() {
    // The chrome takes the primary note's border; an old file's
    // chrome_border line is ignored.
    let text = default_settings(Scope::File);
    assert!(!text.contains("chrome_border"));
    assert_eq!(kind_of("chrome_border"), None);
    let base = Settings::default();
    assert_eq!(Settings::parse("chrome_border: square", &base), base);
}

#[test]
fn map_note_sizes_are_ten_to_a_hundred_percent() {
    let base = Settings::default();
    assert_eq!((base.note_width, base.note_height), (30.0, 80.0));
    let parse = |text: &str| Settings::parse(text, &base);
    let set = parse("note_width: 45\nnote_height: 60");
    assert_eq!((set.note_width, set.note_height), (45.0, 60.0));
    let wild = parse("note_width: 5\nnote_height: 120");
    assert_eq!((wild.note_width, wild.note_height), (30.0, 80.0), "kept");
    let text = default_settings(Scope::File);
    assert!(text.contains("note_width: 30") && text.contains("note_height: 80"));
}

#[test]
fn booleans_are_true_or_false() {
    assert!(
        parse(&default_settings(Scope::File)).dim_others,
        "on by default"
    );
    let off = default_settings(Scope::File).replace("dim_others: true", "dim_others: false");
    assert!(!parse(&off).dim_others);
    let junk = default_settings(Scope::File).replace("dim_others: true", "dim_others: yes");
    assert!(parse(&junk).dim_others, "anything else is ignored");
    assert!(!Kind::Bool.is_typed());
    assert!(!Kind::Choice(Wallpaper::NAMES).is_typed());
}

#[test]
fn gpu_rendering_is_off_by_default_and_saved_with_the_file() {
    let text = default_settings(Scope::File);
    assert!(text.contains("\ngpu_rendering: false\n"));
    assert!(!parse(&text).gpu_rendering);
    let on = text.replace("gpu_rendering: false", "gpu_rendering: true");
    assert!(parse(&on).gpu_rendering);
    let mut values = Values::new();
    store(&on, &mut values, &Values::new());
    assert_eq!(values.get(GPU_RENDERING), Some(&Value::Bool(true)));
    assert!(Settings::from_values(&values, &Values::new()).gpu_rendering);
    assert_eq!(kind_of(GPU_RENDERING), Some(Kind::Bool));
}

fn at(text: &mut SettingsText, line: usize, col: usize) -> bool {
    text.move_to(Cursor { line, col }, false)
}

fn cursor(text: &SettingsText) -> Cursor {
    text.buffer().cursor()
}

const SAMPLE: &str = "comment\nfont_size: 16\nfont: Hack\ntext: #abc";

#[test]
fn only_typed_values_are_fields() {
    let text = SettingsText::new(SAMPLE);
    assert_eq!(text.fields(), [(1, 11..13), (3, 6..10)]);
    assert_eq!(
        cursor(&text),
        Cursor { line: 1, col: 13 },
        "starts in a field"
    );
}

#[test]
fn clicks_land_in_fields_only() {
    let mut text = SettingsText::new(SAMPLE);
    assert!(at(&mut text, 3, 0));
    assert_eq!(cursor(&text), Cursor { line: 3, col: 6 });
    assert!(!at(&mut text, 0, 2), "comment");
    assert!(!at(&mut text, 2, 9), "fonts are picked, not typed");
    assert_eq!(cursor(&text), Cursor { line: 3, col: 6 });
}

#[test]
fn keys_move_between_fields() {
    let mut text = SettingsText::new(SAMPLE);
    text.apply(EditCommand::Move(Motion::LineStart));
    assert_eq!(cursor(&text).col, 11);
    text.apply(EditCommand::Move(Motion::Left));
    assert_eq!(
        cursor(&text),
        Cursor { line: 1, col: 11 },
        "no field before"
    );
    text.apply(EditCommand::Move(Motion::Down));
    assert_eq!(cursor(&text), Cursor { line: 3, col: 10 });
    text.apply(EditCommand::Move(Motion::LineStart));
    text.apply(EditCommand::Move(Motion::Left));
    assert_eq!(cursor(&text), Cursor { line: 1, col: 13 });
    text.apply(EditCommand::Newline);
    assert_eq!(cursor(&text).line, 3, "Enter goes to the next field");
}

#[test]
fn edits_stay_inside_the_field() {
    let mut text = SettingsText::new(SAMPLE);
    for _ in 0..5 {
        text.apply(EditCommand::Backspace);
    }
    assert_eq!(text.text(), SAMPLE.replace(": 16", ": "));
    text.apply(EditCommand::Delete);
    text.insert("2\n4");
    assert_eq!(text.text(), SAMPLE.replace(": 16", ": 2"));
    text.apply(EditCommand::SelectAll);
    assert_eq!(text.buffer().selected_text().as_deref(), Some("2"));
    text.insert("30");
    assert_eq!(parse(&text.text()).font_size, 30.0);
}

#[test]
fn selections_stay_inside_one_field() {
    let mut text = SettingsText::new(SAMPLE);
    at(&mut text, 3, 7);
    text.move_to(Cursor { line: 0, col: 0 }, true);
    assert_eq!(text.buffer().selected_text().as_deref(), Some("#"));
    text.move_to(Cursor { line: 9, col: 0 }, true);
    assert_eq!(text.buffer().selected_text().as_deref(), Some("abc"));
    text.apply(EditCommand::Select(Motion::WordLeft));
    text.apply(EditCommand::Select(Motion::WordLeft));
    text.apply(EditCommand::Select(Motion::WordLeft));
    assert_eq!(cursor(&text), Cursor { line: 3, col: 6 });
    text.apply(EditCommand::Backspace);
    assert_eq!(
        text.text(),
        SAMPLE.replace(": #abc", ": abc"),
        "the anchor stays"
    );
    assert!(text.select_word(Cursor { line: 1, col: 2 }));
    assert_eq!(text.buffer().selection(), None, "names are not selected");
    assert!(text.select_word(Cursor { line: 1, col: 12 }));
    assert_eq!(text.buffer().selected_text().as_deref(), Some("16"));
}

#[test]
fn set_value_replaces_only_the_value() {
    let mut text = SettingsText::new("c\nfont:   old\nfont_size: 3");
    assert!(text.set_value(FONT, "Hack"));
    assert_eq!(text.text(), "c\nfont:   Hack\nfont_size: 3");
    assert!(!text.set_value("missing", "x"));
}

#[test]
fn settings_side_by_side_are_aligned_in_columns() {
    let text = default_settings(Scope::File);
    let row = |name: &str| text.lines().find(|l| l.contains(name)).unwrap().to_owned();
    let at = |line: &str, name: &str| line.find(name).unwrap();
    let (fonts, sizes) = (row("info_font:"), row("info_size:"));
    assert!(fonts.starts_with("font: "));
    assert_eq!(at(&fonts, "info_font:"), at(&sizes, "info_size:"));
    assert_eq!(
        at(&row("info_style:"), "info_style:"),
        at(&sizes, "info_size:")
    );
    assert_eq!(
        at(&fonts, "info_font:"),
        "font: ".len() + FONT_LINK_COLUMNS + COLUMN_GAP,
        "room for a font link"
    );
    let colors = row("red:");
    assert!(colors.starts_with("background: #ffffff"));
    let settings = parse(&text);
    assert_eq!(settings, Settings::default());
    let line = classify([colors.as_str()]);
    let cells = line[0].settings();
    assert_eq!((cells[0].column, cells[1].column), (0, 1));
    assert_eq!(cells[0].value, "#ffffff");
    assert_eq!(cells[0].end, "background: #ffffff".len());
    assert_eq!(cells[1].end, colors.len());
    assert_eq!(parse("yellow: #010203").theme.canvas[2], Color(0x010203));
    assert_eq!(
        parse("3: #010203").theme.canvas[2],
        Color(0x010203),
        "spec id"
    );
    let theme = Theme::default();
    assert_eq!(theme.canvas_color("1"), Some(theme.canvas[0]));
    assert_eq!(theme.canvas_color("6"), Some(theme.canvas[5]));
    assert_eq!(theme.canvas_color("#102030"), Some(Color(0x102030)));
    assert_eq!(theme.canvas_color("7"), None);
    assert_eq!(theme.canvas_color("123"), None, "not a preset nor #hex");
}

#[test]
fn typing_in_a_column_realigns_the_columns_after_it() {
    let mut text = SettingsText::new(&default_settings(Scope::File));
    let line = text
        .buffer()
        .lines()
        .iter()
        .position(|l| l.starts_with("background:"))
        .unwrap();
    assert!(text.move_to(Cursor { line, col: 19 }, false));
    text.insert("abc");
    let row = text.buffer().line(line).to_owned();
    assert!(
        row.starts_with("background: #ffffffabc        red:"),
        "{row:?}"
    );
    let below = text.buffer().line(line + 1).to_owned();
    assert_eq!(below.find("orange:"), row.find("red:"), "{below:?}");
    assert_eq!(cursor(&text), Cursor { line, col: 22 });
    // Up and down keep to the column; Enter goes on in reading order.
    text.apply(EditCommand::Move(Motion::Down));
    assert_eq!(
        cursor(&text),
        Cursor {
            line: line + 1,
            col: "surface: #f3f3f1".len()
        }
    );
    text.apply(EditCommand::Newline);
    let col = text.buffer().line(line + 1).len();
    assert_eq!(
        cursor(&text),
        Cursor {
            line: line + 1,
            col
        },
        "orange"
    );
    text.apply(EditCommand::Move(Motion::Up));
    assert_eq!(cursor(&text).line, line);
    assert_eq!(cursor(&text).col, text.buffer().line(line).len(), "red");
    // A trailing space typed in the first column is kept while typing.
    assert!(text.move_to(Cursor { line, col: 22 }, false));
    text.insert(" ");
    assert_eq!(cursor(&text), Cursor { line, col: 23 });
    let row = text.buffer().line(line).to_owned();
    assert!(
        row.starts_with("background: #ffffffabc         red:"),
        "{row:?}"
    );
    // Undo takes the space back, alignment and all.
    text.apply(EditCommand::Undo);
    let (row, below) = (text.buffer().line(line), text.buffer().line(line + 1));
    assert!(
        row.starts_with("background: #ffffffabc        red:"),
        "{row:?}"
    );
    assert_eq!(row.find("red:"), below.find("orange:"));
}

#[test]
fn chords_parse_in_any_case_and_order_and_write_canonically() {
    let chord = Chord::parse("ctrl+alt+s").unwrap();
    assert_eq!(chord.to_string(), "Ctrl+Alt+S");
    assert_eq!(
        Chord::parse("  CTRL+SHIFT+P ")
            .map(|c| c.to_string())
            .as_deref(),
        Some("Ctrl+Shift+P")
    );
    assert_eq!(
        Chord::parse("F1").map(|c| c.to_string()).as_deref(),
        Some("F1")
    );
    assert_eq!(
        Chord::parse("shift+f12").map(|c| c.to_string()).as_deref(),
        Some("Shift+F12")
    );
    assert_eq!(
        Chord::parse("Ctrl+,").map(|c| c.to_string()).as_deref(),
        Some("Ctrl+,")
    );
    assert_eq!(
        Chord::parse("Ctrl++").map(|c| c.to_string()).as_deref(),
        Some("Ctrl++")
    );
    assert_eq!(
        Chord::parse("ctrl+space").map(|c| c.to_string()).as_deref(),
        Some("Ctrl+Space")
    );
    assert_eq!(
        Chord::parse("super+z").map(|c| c.to_string()).as_deref(),
        Some("Meta+Z")
    );
    assert_eq!(
        Chord::canonical("control+option+x").as_deref(),
        Some("Ctrl+Alt+X")
    );
}

#[test]
fn invalid_chords_are_rejected() {
    for text in [
        "",
        "   ",
        "a",
        "+",
        "ctrl",
        "ctrl+",
        "ctrl+banana",
        "ctrl+alt",
        "hyper+k",
        "ctrl+\u{1b}",
    ] {
        assert_eq!(Chord::parse(text), None, "{text:?}");
    }
    assert_eq!(
        Chord::parse("escape").map(|c| c.to_string()).as_deref(),
        Some("Escape")
    );
}

#[test]
fn keys_settings_are_keybindings_and_recognized_on_lines() {
    assert_eq!(key_action("keys.help"), Some("help"));
    assert_eq!(key_action("keys.new_note"), Some("new_note"));
    assert_eq!(key_action("keys."), None);
    assert_eq!(key_action("keys.Help"), None, "the slug is lowercase");
    assert_eq!(key_action("keys.a b"), None);
    assert_eq!(key_action("keys"), None);
    assert_eq!(key_action("font_size"), None);
    assert_eq!(kind_of("keys.help"), Some(Kind::Keybinding));
    assert!(!Kind::Keybinding.is_typed(), "set by pressing keys");
    assert_eq!(Kind::Keybinding.next("Ctrl+N"), None);
    let lines = classify(["keys.help: F1", "keys.map: ctrl+m", "unknown: 1"]);
    let first = &lines[0].settings()[0];
    assert_eq!(
        (first.name, first.kind, first.value),
        ("keys.help", Kind::Keybinding, "F1")
    );
    assert_eq!(first.known_name(), None);
    assert_eq!(lines[1].settings()[0].value, "ctrl+m");
    assert_eq!(lines[2], Line::Comment);
    assert_eq!(kind_of("font_size"), Some(Kind::Number));
}

#[test]
fn the_view_lists_keys_lines_with_their_defaults_and_overrides() {
    let keys = [("help", "F1"), ("map", "Ctrl+M"), ("settings", "Ctrl+,")];
    let values: Values = serde_json::from_value(serde_json::json!({"keys.map": "ctrl+b"})).unwrap();
    let text = view_text_with_keys(Scope::File, &values, &Values::new(), &keys);
    assert!(text.contains("keys.help: F1"), "{text}");
    assert!(
        text.contains("keys.map: Ctrl+B"),
        "the override, canonicalized: {text}"
    );
    assert!(text.contains("keys.settings: Ctrl+,"), "{text}");
    assert!(default_settings_with_keys(Scope::File, &keys).contains("keys.help: F1"));
    assert!(
        !default_settings(Scope::File).contains("keys."),
        "no keys without actions"
    );
}

#[test]
fn keys_round_trip_through_the_settings_text_view() {
    let keys = [("help", "F1"), ("map", "Ctrl+M")];
    let mut values = Values::new();
    let text = view_text_with_keys(Scope::File, &Values::new(), &Values::new(), &keys);
    // Storing the untouched view keeps no keys: they are all default.
    store_with_keys(&text, &mut values, &Values::new(), &keys);
    assert!(!values.contains_key("keys.help"), "{values:?}");
    // An override is kept, canonicalized.
    let changed = text.replace("keys.help: F1", "keys.help: ctrl+f1");
    store_with_keys(&changed, &mut values, &Values::new(), &keys);
    assert_eq!(values.get("keys.help"), Some(&Value::from("Ctrl+F1")));
    // Setting it back to the default removes it.
    let back = changed.replace("keys.help: ctrl+f1", "keys.help: F1");
    store_with_keys(&back, &mut values, &Values::new(), &keys);
    assert!(!values.contains_key("keys.help"), "{values:?}");
    // A non-chord value is stored as typed, and ignored when read.
    let junk = text.replace("keys.map: Ctrl+M", "keys.map: banana");
    store_with_keys(&junk, &mut values, &Values::new(), &keys);
    assert_eq!(values.get("keys.map"), Some(&Value::from("banana")));
    let settings = Settings::parse(&junk, &Settings::default());
    assert_eq!(settings.keys.get("map"), None, "invalid: not a binding");
}

#[test]
fn settings_read_key_overrides_and_invalid_ones_keep_the_previous() {
    let base = Settings::default();
    let settings = Settings::parse("keys.help: ctrl+h\nkeys.map: nope", &base);
    assert_eq!(settings.keys.get("help"), Some("Ctrl+H"));
    assert_eq!(settings.keys.get("map"), None, "invalid: kept unset");
    let with_base = Settings {
        keys: {
            let mut k = KeyBindings::default();
            k.set("map", "Ctrl+B");
            k
        },
        ..Settings::default()
    };
    let settings = Settings::parse("keys.map: nope", &with_base);
    assert_eq!(
        settings.keys.get("map"),
        Some("Ctrl+B"),
        "invalid keeps base"
    );
}

#[test]
fn from_values_takes_key_overrides_from_the_file_over_the_defaults() {
    let defaults: Values = serde_json::from_value(serde_json::json!({"keys.help": "f2"})).unwrap();
    let file: Values = serde_json::from_value(serde_json::json!({"keys.map": "ctrl+b"})).unwrap();
    let settings = Settings::from_values(&file, &defaults);
    assert_eq!(settings.keys.get("help"), Some("F2"), "the user's default");
    assert_eq!(settings.keys.get("map"), Some("Ctrl+B"), "the file's own");
    let both: Values = serde_json::from_value(serde_json::json!({"keys.help": "f3"})).unwrap();
    let settings = Settings::from_values(&both, &defaults);
    assert_eq!(settings.keys.get("help"), Some("F3"), "the file's own wins");
    assert_eq!(key_chord(&both, "help").as_deref(), Some("F3"));
    assert_eq!(key_chord(&both, "map"), None);
}

#[test]
fn script_shortcut_values_parse_and_write_canonically() {
    let script = ScriptShortcut::parse("backup", "ctrl+alt+b | ./backup.sh").unwrap();
    assert_eq!(
        (
            script.name.as_str(),
            script.chord.as_str(),
            script.command.as_str()
        ),
        ("backup", "Ctrl+Alt+B", "./backup.sh")
    );
    assert_eq!(script.to_value(), "Ctrl+Alt+B | ./backup.sh");
    assert_eq!(
        ScriptShortcut::parse("x", "ctrl+k |").map(|s| s.command),
        None,
        "no command"
    );
    assert_eq!(
        ScriptShortcut::parse("x", "banana | ls"),
        None,
        "not a chord"
    );
    assert_eq!(ScriptShortcut::parse("x", "ls"), None, "no |");
    assert_eq!(
        ScriptShortcut::parse("x", "ctrl+k | "),
        None,
        "blank command"
    );
    // The command may hold a | itself.
    let script = ScriptShortcut::parse("x", "F5 | echo a | b").unwrap();
    assert_eq!(script.command, "echo a | b");
    assert_eq!(ScriptShortcut::parse("x", "f5 | ls").unwrap().chord, "F5");
}

#[test]
fn scripts_set_remove_rename_and_flag_duplicates() {
    let mut scripts = Scripts::default();
    scripts.set("backup", "ctrl+b", "./b.sh").unwrap();
    assert_eq!(scripts.len(), 1);
    assert_eq!(scripts.get_chord("Ctrl+B").unwrap().command, "./b.sh");
    assert_eq!(scripts.get_chord("ctrl+shift+b"), None);
    assert_eq!(scripts.set("x", "banana", "ls"), Err(ScriptError::BadChord));
    assert_eq!(scripts.set("x", "F5", "  "), Err(ScriptError::EmptyCommand));
    assert_eq!(
        scripts.set("other", "ctrl+b", "ls"),
        Err(ScriptError::ChordTaken)
    );
    assert_eq!(scripts.len(), 1, "nothing added on error");
    // Setting the same name again replaces it, even on the same chord.
    scripts.set("backup", "Ctrl+B", "./b2.sh").unwrap();
    assert_eq!(scripts.len(), 1);
    assert_eq!(scripts.find("backup").unwrap().command, "./b2.sh");
    scripts.set("other", "F5", "ls").unwrap();
    assert_eq!(scripts.rename("other", "run"), Ok(()));
    assert_eq!(scripts.find("run").unwrap().chord, "F5");
    assert_eq!(scripts.rename("run", "backup"), Err(ScriptError::NameTaken));
    assert_eq!(
        scripts.rename("run", "Bad Name"),
        Err(ScriptError::NameTaken)
    );
    assert_eq!(scripts.rename("missing", "x"), Err(ScriptError::NameTaken));
    assert!(scripts.remove("run"));
    assert!(!scripts.remove("run"));
    assert_eq!(scripts.len(), 1);
}

#[test]
fn script_settings_are_recognized_on_lines() {
    assert_eq!(script_name("script.backup"), Some("backup"));
    assert_eq!(script_name("script."), None);
    assert_eq!(script_name("script.A"), None, "the slug is lowercase");
    assert_eq!(script_name("keys.help"), None);
    assert_eq!(kind_of("script.backup"), Some(Kind::Script));
    assert!(Kind::Script.is_typed(), "the value is typed text");
    let lines = classify(["script.backup: Ctrl+B | ./b.sh", "unknown: 1"]);
    let s = &lines[0].settings()[0];
    assert_eq!(
        (s.name, s.kind, s.value),
        ("script.backup", Kind::Script, "Ctrl+B | ./b.sh")
    );
    assert_eq!(s.known_name(), None);
    assert_eq!(lines[1], Line::Comment);
}

#[test]
fn script_lines_round_trip_through_the_settings_text_view() {
    let mut values: Values = serde_json::from_value(serde_json::json!({
        "script.backup": "ctrl+b | ./b.sh",
        "script.run": "F5 | ls"
    }))
    .unwrap();
    let keys = [("help", "F1")];
    let text = view_text_with_keys(Scope::File, &values, &Values::new(), &keys);
    assert!(text.contains("script.backup: Ctrl+B | ./b.sh"), "{text}");
    assert!(text.contains("script.run: F5 | ls"), "{text}");
    // Storing the untouched view keeps the entries, canonicalized.
    let mut stored = Values::new();
    store_with_keys(&text, &mut stored, &Values::new(), &keys);
    assert_eq!(
        stored.get("script.backup"),
        Some(&Value::from("Ctrl+B | ./b.sh"))
    );
    assert_eq!(stored.get("script.run"), Some(&Value::from("F5 | ls")));
    // Editing a line stores the edit.
    let changed = text.replace("script.run: F5 | ls", "script.run: F6 | ls -l");
    store_with_keys(&changed, &mut stored, &Values::new(), &keys);
    assert_eq!(stored.get("script.run"), Some(&Value::from("F6 | ls -l")));
    // An invalid value is not stored; an empty one removes the entry.
    let junk = changed.replace("script.run: F6 | ls -l", "script.run: banana | ls");
    store_with_keys(&junk, &mut stored, &Values::new(), &keys);
    assert!(!stored.contains_key("script.run"), "{stored:?}");
    let empty = changed.replace("script.run: F6 | ls -l", "script.run: ");
    store_with_keys(&empty, &mut stored, &Values::new(), &keys);
    assert!(!stored.contains_key("script.run"), "{stored:?}");
    // A line left out of the text is removed (so reset clears them).
    let dropped = text.replace("script.run: F5 | ls\n", "");
    store_with_keys(&dropped, &mut stored, &Values::new(), &keys);
    assert!(!stored.contains_key("script.run"), "{stored:?}");
    assert_eq!(
        stored.get("script.backup"),
        Some(&Value::from("Ctrl+B | ./b.sh")),
        "the other stays"
    );
    // A file's script equal to the user's default is not stored.
    let defaults: Values =
        serde_json::from_value(serde_json::json!({"script.run": "F5 | ls"})).unwrap();
    store_with_keys(&text, &mut values, &defaults, &keys);
    assert!(!values.contains_key("script.run"), "{values:?}");
    assert_eq!(
        values.get("script.backup"),
        Some(&Value::from("Ctrl+B | ./b.sh"))
    );
}

#[test]
fn from_values_takes_scripts_from_the_file_over_the_defaults() {
    let defaults: Values =
        serde_json::from_value(serde_json::json!({"script.run": "F5 | ls"})).unwrap();
    let file: Values =
        serde_json::from_value(serde_json::json!({"script.backup": "ctrl+b | ./b.sh"})).unwrap();
    let settings = Settings::from_values(&file, &defaults);
    assert_eq!(settings.scripts.len(), 2);
    assert_eq!(settings.scripts.get_chord("F5").unwrap().name, "run");
    assert_eq!(settings.scripts.get_chord("Ctrl+B").unwrap().name, "backup");
    let both: Values =
        serde_json::from_value(serde_json::json!({"script.run": "F6 | ls -l"})).unwrap();
    let settings = Settings::from_values(&both, &defaults);
    assert_eq!(
        settings.scripts.get_chord("F6").unwrap().command,
        "ls -l",
        "the file's own wins"
    );
    assert_eq!(settings.scripts.get_chord("F5"), None);
    // Invalid entries are ignored when read.
    let junk: Values =
        serde_json::from_value(serde_json::json!({"script.bad": "banana | ls"})).unwrap();
    assert!(Scripts::from_values(&junk).is_empty());
    assert!(Settings::from_values(&junk, &Values::new())
        .scripts
        .is_empty());
}

#[test]
fn scratch_group_is_off_by_default_and_saved_with_the_file() {
    let text = default_settings(Scope::File);
    assert!(text.contains("\nscratch_group: false\n"), "{text}");
    assert!(!parse(&text).scratch_group);
    let on = text.replace("scratch_group: false", "scratch_group: true");
    assert!(parse(&on).scratch_group);
    let mut values = Values::new();
    store(&on, &mut values, &Values::new());
    assert_eq!(values.get(SCRATCH_GROUP), Some(&Value::Bool(true)));
    assert!(Settings::from_values(&values, &Values::new()).scratch_group);
    assert_eq!(kind_of(SCRATCH_GROUP), Some(Kind::Bool));
}
