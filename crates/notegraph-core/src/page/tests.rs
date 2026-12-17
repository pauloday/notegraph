use super::*;

fn page(title: &str, paragraphs: &[&str]) -> Page {
    Page::from_parts(
        NodeId::from("p"),
        title.into(),
        paragraphs.iter().map(|p| p.to_string()).collect(),
    )
}

fn at(line: usize, col: usize) -> Cursor {
    Cursor { line, col }
}

#[test]
fn first_line_is_the_title() {
    let page = page("Groceries", &["milk", "eggs"]);
    assert_eq!(page.title(), "Groceries");
    let paragraphs: Vec<_> = page.paragraphs().collect();
    assert_eq!(paragraphs, ["milk", "eggs"]);
}

#[test]
fn enter_on_the_title_starts_the_first_paragraph() {
    let mut page = Page::new(NodeId::from("p"));
    page.insert("Title");
    page.apply(EditCommand::Newline, 90);
    page.insert("body");
    assert_eq!(page.title(), "Title");
    assert_eq!(page.paragraphs().count(), 1);
}

#[test]
fn title_rows_leave_room_for_the_prefix() {
    let page = page("abcdefgh", &["abcdefgh"]);
    assert_eq!(page.rows(0, 6), [0..4, 4..8]);
    assert_eq!(page.rows(1, 6), [0..6, 6..8]);
}

#[test]
fn up_and_down_move_through_wrapped_rows() {
    // Paragraph wraps as "aaa ", "bbb ", "ccc" at width 4.
    let mut page = page("t", &["aaa bbb ccc", "dd"]);
    page.set_cursor(at(1, 1));
    page.apply(EditCommand::Move(Motion::Down), 4);
    assert_eq!(page.cursor(), at(1, 5));
    page.apply(EditCommand::Move(Motion::Down), 4);
    assert_eq!(page.cursor(), at(1, 9));
    page.apply(EditCommand::Move(Motion::Down), 4);
    assert_eq!(page.cursor(), at(2, 1));
    page.apply(EditCommand::Move(Motion::Up), 4);
    page.apply(EditCommand::Move(Motion::Up), 4);
    assert_eq!(page.cursor(), at(1, 5));
}

#[test]
fn vertical_movement_keeps_screen_column_across_title_prefix() {
    let mut page = page("title", &["paragraph"]);
    page.set_cursor(at(1, 6));
    page.apply(EditCommand::Move(Motion::Up), 90);
    // Screen column 6 is title column 4, after the "# " prefix.
    assert_eq!(page.cursor(), at(0, 4));
    page.apply(EditCommand::Move(Motion::Down), 90);
    assert_eq!(page.cursor(), at(1, 6));
}

#[test]
fn vertical_movement_stops_at_edges() {
    let mut page = page("t", &["x"]);
    page.apply(EditCommand::Move(Motion::Up), 90);
    assert_eq!(page.cursor(), at(0, 0));
    page.set_cursor(at(1, 1));
    page.apply(EditCommand::Move(Motion::Down), 90);
    assert_eq!(page.cursor(), at(1, 1));
}

#[test]
fn shift_down_selects_by_wrapped_row() {
    let mut page = page("t", &["aaa bbb ccc"]);
    page.set_cursor(at(1, 1));
    page.apply(EditCommand::Select(Motion::Down), 4);
    assert_eq!(page.buffer().selected_text().as_deref(), Some("aa b"));
    page.apply(EditCommand::Move(Motion::Up), 4);
    assert_eq!(page.buffer().selection(), None);
    assert_eq!(page.cursor(), at(1, 1));
}

#[test]
fn set_title_replaces_the_title_as_one_undo_step() {
    let mut p = page("Ru", &["body"]);
    p.set_cursor(Cursor { line: 0, col: 1 });
    p.set_title("Rust");
    assert_eq!(p.buffer().lines(), ["Rust", "body"]);
    assert_eq!(p.cursor(), Cursor { line: 0, col: 4 });
    p.apply(EditCommand::Undo, 80);
    assert_eq!(p.title(), "Ru");
}

#[test]
fn empty_and_title_only_pages() {
    assert!(page("", &["", "  "]).is_empty());
    let title = page("t", &[" "]);
    assert!(!title.is_empty());
    assert!(title.is_title_only());
    assert!(!page("t", &["text"]).is_title_only());
}

fn typed(page: &mut Page, keys: &str) {
    for c in keys.chars() {
        let command = match c {
            '\n' => EditCommand::Newline,
            '\t' => EditCommand::NextCell,
            '<' => EditCommand::PreviousCell,
            '\x08' => EditCommand::Backspace,
            c => EditCommand::Insert(c.to_string()),
        };
        page.apply(command, 90);
    }
}

fn lines(page: &Page) -> Vec<&str> {
    page.buffer().lines()[1..]
        .iter()
        .map(String::as_str)
        .collect()
}

#[test]
fn a_table_is_typed_with_pipes_tab_and_enter() {
    let mut p = page("T", &[]);
    p.set_cursor(at(0, 1));
    typed(&mut p, "\n|Name|Qty\tApple\t3\tPear\t12");
    assert_eq!(
        lines(&p),
        [
            "| Name  | Qty |",
            "|-------|-----|",
            "| Apple | 3   |",
            "| Pear  | 12  |",
        ]
    );
    assert_eq!(p.cursor(), at(4, 12));
    // Enter adds a row; Enter on that empty last row ends the table.
    typed(&mut p, "\n\nafter");
    assert_eq!(lines(&p)[4..], ["after"]);
}

#[test]
fn spaces_inside_cells_are_typed_normally() {
    let mut p = page("T", &["|"]);
    p.set_cursor(at(1, 1));
    typed(&mut p, "green ones|x");
    assert_eq!(lines(&p), ["| green ones | x   |"]);
}

#[test]
fn shift_tab_goes_back_and_tab_skips_the_separator() {
    let mut p = page("T", &["| a | b |", "|---|---|", "| c | d |"]);
    p.set_cursor(at(1, 3));
    typed(&mut p, "\t");
    assert_eq!(p.cursor(), at(1, 9), "end of b");
    typed(&mut p, "\t");
    assert_eq!(p.cursor(), at(3, 3), "end of c");
    typed(&mut p, "<<");
    assert_eq!(p.cursor(), at(1, 3));
    typed(&mut p, "<");
    assert_eq!(p.cursor(), at(1, 3), "stays in the first cell");
}

#[test]
fn up_and_down_step_over_the_separator() {
    let mut p = page("T", &["| a | b |", "|---|---|", "| c | d |"]);
    p.set_cursor(at(1, 7));
    p.apply(EditCommand::Move(Motion::Down), 90);
    assert_eq!(p.cursor(), at(3, 7));
    p.apply(EditCommand::Move(Motion::Up), 90);
    assert_eq!(p.cursor(), at(1, 7));
}

#[test]
fn backspace_at_a_cell_start_moves_back_a_cell() {
    let mut p = page("T", &["| ab  | c   |"]);
    p.set_cursor(at(1, 9));
    typed(&mut p, "\x08");
    assert_eq!(lines(&p), ["| ab  |     |"]);
    typed(&mut p, "\x08");
    assert_eq!(p.cursor(), at(1, 4), "end of ab");
    typed(&mut p, "\x08");
    assert_eq!(lines(&p), ["| a   |     |"]);
}

#[test]
fn typing_in_a_table_undoes_with_its_alignment() {
    let mut p = page("T", &["| a   |", "| b   |"]);
    p.set_cursor(at(2, 3));
    typed(&mut p, "cdef");
    assert_eq!(lines(&p), ["| a     |", "| bcdef |"]);
    p.apply(EditCommand::Undo, 90);
    assert_eq!(lines(&p), ["| a   |", "| b   |"]);
}

#[test]
fn rows_and_columns_are_added_and_deleted() {
    let mut p = page("T", &["| a | b |", "|---|---|", "| c | d |"]);
    p.set_cursor(at(3, 3));
    p.add_table_column();
    assert_eq!(lines(&p)[2], "| c   |     | d   |");
    assert_eq!(p.cursor(), at(3, 8));
    p.delete_table_column();
    assert_eq!(lines(&p)[0], "| a   | b   |");
    p.add_table_row();
    assert_eq!(lines(&p).len(), 4);
    assert_eq!(p.cursor().line, 4);
    p.delete_table_row();
    assert_eq!(lines(&p).len(), 3);
    assert_eq!(p.table_cell(), Some((0, 2)));
}

#[test]
fn table_rows_do_not_wrap() {
    let p = page("T", &["| a long row of text |"]);
    assert_eq!(p.rows(1, 5), vec![0..22; 1]);
}

#[test]
fn backspacing_through_a_table_deletes_it() {
    let mut p = page("T", &["before"]);
    p.set_cursor(at(1, 6));
    typed(&mut p, "\n|Fruit|Qty\tApple\t3\tPear\t12");
    let mut longest = p.buffer().text().chars().count();
    for _ in 0..200 {
        p.apply(EditCommand::Backspace, 90);
        let len = p.buffer().text().chars().count();
        assert!(len <= longest, "grew to {:?}", p.buffer().text());
        longest = len;
    }
    assert_eq!(p.buffer().text(), "");

    let mut lone = page("T", &[]);
    lone.set_cursor(at(0, 1));
    typed(&mut lone, "\n|\x08");
    assert_eq!(lines(&lone), [""], "a lone pipe is deleted");
}

#[test]
fn backspace_at_a_row_start_goes_to_the_row_above() {
    let mut p = page("T", &["| a   | b   |", "|-----|-----|", "| c   | d   |"]);
    p.set_cursor(at(3, 2));
    typed(&mut p, "\x08");
    assert_eq!(p.cursor(), at(1, 9), "end of b, over the separator");
    assert_eq!(lines(&p).len(), 3, "a row with text stays");
}

#[test]
fn delete_at_the_end_of_a_row_does_not_join_the_next() {
    let mut p = page("T", &["| a   |", "| b   |"]);
    p.set_cursor(at(1, 7));
    p.apply(EditCommand::Delete, 90);
    assert_eq!(lines(&p), ["| a   |", "| b   |"]);
}

#[test]
fn enter_in_a_list_item_continues_the_list() {
    let mut p = page("T", &["- milk", "  9. eggs", "* "]);
    p.set_cursor(at(1, 6));
    p.apply(EditCommand::Newline, 80);
    assert_eq!(p.buffer().line(2), "- ");
    assert_eq!(p.cursor(), at(2, 2));
    p.insert("bread");
    p.set_cursor(at(3, 9));
    p.apply(EditCommand::Newline, 80);
    assert_eq!(p.buffer().line(4), "  10. ");
    assert_eq!(p.cursor(), at(4, 6));
    // One undo takes the new item away whole.
    p.apply(EditCommand::Undo, 80);
    assert_eq!(p.buffer().line_count(), 5);
    assert_eq!(p.buffer().line(3), "  9. eggs");
}

#[test]
fn enter_on_an_empty_list_item_ends_the_list() {
    let mut p = page("T", &["- milk", "- "]);
    p.set_cursor(at(2, 2));
    p.apply(EditCommand::Newline, 80);
    assert_eq!(p.buffer().lines(), ["T", "- milk", ""]);
    assert_eq!(p.cursor(), at(2, 0));
    // Before the marker, and outside lists, Enter splits as usual.
    p.set_cursor(at(1, 0));
    p.apply(EditCommand::Newline, 80);
    assert_eq!(p.buffer().lines(), ["T", "", "- milk", ""]);
}

#[test]
fn enter_in_a_task_starts_an_open_task() {
    let mut p = page("T", &["- [x] milk", "- [ ] "]);
    p.set_cursor(at(1, 10));
    p.apply(EditCommand::Newline, 80);
    assert_eq!(p.buffer().line(2), "- [ ] ");
    assert_eq!(p.cursor(), at(2, 6));
    // An empty task ends the list.
    p.set_cursor(at(3, 6));
    p.apply(EditCommand::Newline, 80);
    assert_eq!(p.buffer().line(3), "");
}

#[test]
fn toggle_check_ticks_clears_and_adds_checkboxes() {
    let mut p = page(
        "T",
        &["- [ ] milk", "  1. [X] eggs", "* bread", "jam", "## Shop"],
    );
    assert!(p.toggle_check(1));
    assert_eq!(p.buffer().line(1), "- [x] milk");
    assert!(p.toggle_check(1));
    assert_eq!(p.buffer().line(1), "- [ ] milk");
    assert!(p.toggle_check(2));
    assert_eq!(p.buffer().line(2), "  1. [ ] eggs");
    // A list item gets a box after its marker, the cursor kept on
    // its text.
    p.set_cursor(at(3, 4));
    assert!(p.toggle_check(3));
    assert_eq!(p.buffer().line(3), "* [ ] bread");
    assert_eq!(p.cursor(), at(3, 8));
    assert!(p.toggle_check(4));
    assert_eq!(p.buffer().line(4), "- [ ] jam");
    // No box on the title or a heading.
    assert!(!p.toggle_check(0));
    assert!(!p.toggle_check(5));
    assert_eq!(p.buffer().line(5), "## Shop");
    // Each toggle is one undo step.
    p.apply(EditCommand::Undo, 80);
    assert_eq!(p.buffer().line(4), "jam");
}

#[test]
fn sort_checks_puts_completed_last_then_first_and_back() {
    let mut p = page(
        "T",
        &[
            "intro",
            "- [ ] zebra",
            "- [x] Apple",
            "- [ ] mango",
            "- [x] banana",
            "1. [ ] numbered",
            "- plain bullet",
            "outro",
        ],
    );
    p.set_cursor(at(2, 6));
    // First press: open items first, completed last, each group by
    // text; numbered items and plain bullets are left alone; the
    // cursor stays on its paragraph.
    assert!(p.sort_checks());
    let lines: Vec<&str> = (0..p.buffer().line_count())
        .map(|l| p.buffer().line(l))
        .collect();
    assert_eq!(
        lines,
        [
            "T",
            "intro",
            "- [ ] mango",
            "- [ ] zebra",
            "- [x] Apple",
            "- [x] banana",
            "1. [ ] numbered",
            "- plain bullet",
            "outro"
        ]
    );
    assert_eq!(p.cursor().line, 3, "the cursor followed its item");
    // Second press: completed first, then open, and back again.
    assert!(p.sort_checks());
    let lines: Vec<&str> = (0..p.buffer().line_count())
        .map(|l| p.buffer().line(l))
        .collect();
    assert_eq!(
        lines,
        [
            "T",
            "intro",
            "- [x] Apple",
            "- [x] banana",
            "- [ ] mango",
            "- [ ] zebra",
            "1. [ ] numbered",
            "- plain bullet",
            "outro"
        ]
    );
    assert!(p.sort_checks());
    assert_eq!(p.buffer().line(2), "- [ ] mango");
    // Each sort is one undo step.
    p.apply(EditCommand::Undo, 80);
    assert_eq!(p.buffer().line(2), "- [x] Apple");
}

#[test]
fn sort_checks_keeps_paragraph_keys_with_their_lines() {
    let mut p = page("T", &["- [ ] b", "- [x] a"]);
    let (key_b, key_a) = (p.key(1), p.key(2));
    p.set_cursor(at(1, 0));
    assert!(p.sort_checks());
    assert_eq!(p.buffer().line(1), "- [ ] b");
    assert_eq!(p.buffer().line(2), "- [x] a");
    assert_eq!(p.key(1), key_b, "links follow the paragraph, not the line");
    assert_eq!(p.key(2), key_a);
}

#[test]
fn sort_checks_ignores_paragraphs_without_checkbox_items() {
    let mut p = page("T", &["- [ ] only", "plain", "- bullet", "1. [ ] num"]);
    for line in [0, 2, 3, 4] {
        p.set_cursor(at(line, 0));
        assert!(!p.sort_checks(), "line {line}");
    }
    assert_eq!(p.buffer().line(1), "- [ ] only");
}

#[test]
fn checklist_lines_turns_each_paragraph_in_a_range_into_an_open_task() {
    let mut p = page("T", &["- [x] milk", "* bread", "jam", "## Shop", "plain"]);
    assert!(p.checklist_lines(1, 5));
    // A task keeps its tick; a list item gets an open box after its
    // marker; plain paragraphs become open tasks; a heading is left.
    assert_eq!(p.buffer().line(1), "- [x] milk");
    assert_eq!(p.buffer().line(2), "* [ ] bread");
    assert_eq!(p.buffer().line(3), "- [ ] jam");
    assert_eq!(p.buffer().line(4), "## Shop");
    assert_eq!(p.buffer().line(5), "- [ ] plain");
    // Running it again changes nothing.
    assert!(!p.checklist_lines(1, 5));
    // The title is never touched.
    assert!(!p.checklist_lines(0, 0));
    assert_eq!(p.buffer().line(0), "T");
}

fn log_page() -> Page {
    let sessions = BTreeMap::from([(
        "2026-01-01T09:00:00Z".to_owned(),
        Session {
            name: Some("first".into()),
            text: "old\nlines".into(),
        },
    )]);
    Page::from_log(
        NodeId::from("l"),
        "Build".into(),
        Log::new("./build.log".into(), sessions, String::new()),
    )
}

#[test]
fn a_log_note_shows_its_links_and_time_then_its_session() {
    let p = log_page();
    assert_eq!(
        p.buffer().lines(),
        [
            "Build",
            "(1) session: first  input file: ./build.log",
            "2026-01-01 09:00:00 UTC  [ ] executable?",
            "old",
            "lines"
        ]
    );
    assert_eq!(p.body_start(), 3);
    assert_eq!(p.log_line(1), Some(LogLine::Links));
    assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["old", "lines"]);
    assert_eq!(
        (p.paragraph_index(2), p.paragraph_index(4)),
        (None, Some(1))
    );
    assert_eq!(p.line_of_paragraph(1), 4);
    assert_eq!(
        p.log_links(1),
        [(0..12, LogLink::Session), (20..31, LogLink::Input)]
    );
    assert_eq!(p.log_link_at(1, 25), Some(LogLink::Input));
    assert_eq!(p.log_link_at(1, 15), None, "the name");
    assert_eq!(p.typed_input(), Some("./build.log"));
}

#[test]
fn edits_to_a_log_notes_fixed_text_are_undone() {
    let mut p = log_page();
    let before = p.buffer().lines().to_vec();
    // In a label, on the time line, joining the text to the header,
    // splitting the links line, or into the gap between the links:
    // all refused.
    for (cursor, command) in [
        (at(1, 3), EditCommand::Insert("x".into())),
        (at(1, 25), EditCommand::Insert("x".into())),
        (at(2, 2), EditCommand::Insert("x".into())),
        (at(3, 0), EditCommand::Backspace),
        (at(2, 23), EditCommand::Delete),
        (at(1, 15), EditCommand::Newline),
        (at(1, 13), EditCommand::Backspace),
        (at(1, 19), EditCommand::Backspace),
    ] {
        p.set_cursor(cursor);
        p.apply(command.clone(), 80);
        assert_eq!(p.buffer().lines(), before, "{command:?} at {cursor:?}");
    }
    // The name, the path and the text can be typed.
    p.set_cursor(at(1, 43));
    p.insert("2");
    p.set_cursor(at(1, 18));
    p.insert("!");
    p.set_cursor(at(4, 5));
    p.apply(EditCommand::Newline, 80);
    assert_eq!(
        p.buffer().line(1),
        "(1) session: first!  input file: ./build.log2"
    );
    assert_eq!(p.typed_input(), Some("./build.log2"));
    assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["old", "lines", ""]);
    // Enter on the title goes to the text.
    p.set_cursor(at(0, 2));
    p.apply(EditCommand::Newline, 80);
    assert_eq!(p.cursor(), at(3, 0));
    // Undo takes back typing, not the header.
    p.apply(EditCommand::Undo, 80);
    assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["old", "lines"]);
    let saved = p.log_sessions();
    assert_eq!(
        saved["2026-01-01T09:00:00Z"].name.as_deref(),
        Some("first!")
    );
}

#[test]
fn a_log_read_again_keeps_its_live_session() {
    let mut live = log_page();
    live.start_log_session("2026-02-01T00:00:00Z".into());
    assert!(live.set_live_text("built"));
    // The same note as its file has it, saved before the session began.
    let mut again = log_page();
    assert_eq!(again.live_text(), None);
    again.keep_live_log(&live);
    assert_eq!(again.live_text().as_deref(), Some("built"));
    assert!(again.set_live_text("built\nok"), "fed as before");
}

#[test]
fn sessions_start_feed_and_switch() {
    let mut p = log_page();
    p.start_log_session("2026-02-01T00:00:00Z".into());
    // The new, empty session is shown and live.
    assert_eq!(p.buffer().line(1), "(2) session:   input file: ./build.log");
    assert_eq!(
        p.buffer().line(2),
        "2026-02-01 00:00:00 UTC  [ ] executable?"
    );
    assert_eq!(p.paragraphs().collect::<Vec<_>>(), [""]);
    assert!(p.set_live_text("built\nok"));
    assert!(!p.set_live_text("built\nok"), "no change");
    assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["built", "ok"]);
    p.set_cursor(at(4, 2));
    p.insert("!");
    assert_eq!(p.live_text().as_deref(), Some("built\nok!"));
    // Showing the old session keeps the live one fed.
    p.show_log_session("2026-01-01T09:00:00Z");
    assert_eq!(
        p.buffer().line(1),
        "(2) session: first  input file: ./build.log"
    );
    assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["old", "lines"]);
    assert!(p.set_live_text("rebuilt"));
    assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["old", "lines"]);
    assert_eq!(p.live_text().as_deref(), Some("rebuilt"));
    // The file gone, a new session starts; the note stays on the old
    // one it was showing.
    p.end_log_session();
    assert_eq!(p.live_text(), None);
    p.start_log_session("2026-03-01T00:00:00Z".into());
    assert_eq!(
        p.buffer().line(2),
        "2026-01-01 09:00:00 UTC  [ ] executable?"
    );
    let saved = p.log_sessions();
    assert_eq!(saved.len(), 4, "the live one is kept while empty");
    assert!(saved.contains_key(log::DEFAULTS));
    assert_eq!(saved["2026-02-01T00:00:00Z"].text, "rebuilt");
}

#[test]
fn a_conflict_adds_a_line_and_a_new_log_note_edits_its_default_contents() {
    let mut p = Page::new_log(NodeId::from("n"), "Log".into());
    assert_eq!(
        p.buffer().lines(),
        [
            "Log",
            "(0) session:   input file: ",
            &format!("{DEFAULTS_TEXT}  [ ] executable?"),
            ""
        ]
    );
    p.set_cursor(at(3, 0));
    p.insert("x");
    assert_eq!(p.log_defaults(), "x", "the default contents are typed in");
    p.set_cursor(at(3, 0));
    p.apply(EditCommand::Delete, 80);
    p.set_log_input("/tmp/in".into());
    p.set_log_conflict(true);
    assert_eq!(p.buffer().line(1), CONFLICT_TEXT);
    assert_eq!(p.buffer().line(2), "(0) session:   input file: /tmp/in");
    assert_eq!(p.body_start(), 4);
    p.set_log_conflict(false);
    assert_eq!(p.buffer().line(1), "(0) session:   input file: /tmp/in");
    assert!(!p.is_empty());
}

#[test]
fn a_file_note_edits_its_file_text_and_keeps_no_sessions() {
    let mut p = Page::new_file(NodeId::from("f"), "Todo".into());
    assert_eq!(p.buffer().lines(), ["Todo", "input file: ", ""]);
    assert_eq!(p.log_links(1), [(0..11, LogLink::Input)]);
    p.set_log_input("~/todo.md".into());
    p.set_log_conflict(true);
    assert_eq!(p.buffer().line(1), MISSING_TEXT);
    p.set_log_conflict(false);
    // Opened: its text is the file's, edited in place.
    p.start_log_session(log::FILE_SESSION.into());
    assert!(p.set_live_text("- [ ] milk\n- [ ] eggs"));
    assert_eq!(
        p.buffer().lines(),
        ["Todo", "input file: ~/todo.md", "- [ ] milk", "- [ ] eggs"]
    );
    assert!(p.toggle_check(2));
    assert_eq!(p.live_text().as_deref(), Some("- [x] milk\n- [ ] eggs"));
    assert!(
        p.log_sessions().is_empty(),
        "nothing kept in the notes file"
    );
    // The file gone: the text stays but can't be edited.
    p.end_log_session();
    assert_eq!(p.live_text(), None);
    assert!(!p.toggle_check(3));
    assert_eq!(p.buffer().line(3), "- [ ] eggs");
}

#[test]
fn a_paragraph_covers_the_list_below_it() {
    // Line 1 is the parent of the list: it covers the whole list,
    // nested and checkbox items included, but the blank line and the
    // plain line after the list break it.
    let p = page(
        "T",
        &[
            "Plan",        // 1
            "- milk",      // 2
            "  - [ ] oat", // 3
            "- eggs",      // 4
            "",            // 5
            "- bread",     // 6
            "after",       // 7
        ],
    );
    assert_eq!(p.paragraph_range(0), (0, 0), "the title alone");
    assert_eq!(p.paragraph_range(1), (1, 4), "the parent covers the list");
    assert_eq!(
        p.paragraph_range(2),
        (2, 3),
        "an item covers its nested list"
    );
    assert_eq!(p.paragraph_range(3), (3, 3), "a nested item alone");
    assert_eq!(p.paragraph_range(4), (4, 4), "a blank line alone");
    assert_eq!(p.paragraph_range(5), (5, 5), "a list after a blank line");
    assert_eq!(
        p.paragraph_range(6),
        (6, 6),
        "a plain line not above a list"
    );
    assert_eq!(p.paragraph_range(7), (7, 7));
    assert_eq!(p.paragraph_range(99), (99, 99), "past the end");
}

#[test]
fn paragraph_ranges_over_all_the_list_shapes() {
    // A list at the top of the page: every entry is its own paragraph.
    let p = page("T", &["- one", "- two", "1. three"]);
    assert_eq!(p.paragraph_range(1), (1, 1));
    assert_eq!(p.paragraph_range(2), (2, 2));
    assert_eq!(p.paragraph_range(3), (3, 3));
    // List, then a plain line: the list's last entry covers itself.
    let p = page("T", &["- one", "- two", "plain"]);
    assert_eq!(p.paragraph_range(2), (2, 2));
    assert_eq!(p.paragraph_range(3), (3, 3), "plain after a list");
    // Nested lists: an item covers its deeper items only.
    let p = page("T", &["- a", "  - b", "    - c", "  - d", "- e"]);
    assert_eq!(p.paragraph_range(1), (1, 4));
    assert_eq!(p.paragraph_range(2), (2, 3));
    assert_eq!(p.paragraph_range(3), (3, 3));
    assert_eq!(p.paragraph_range(4), (4, 4));
    assert_eq!(p.paragraph_range(5), (5, 5));
    // Checkbox items are list entries like any other.
    let p = page("T", &["Tasks", "- [ ] milk", "- [x] eggs", "done"]);
    assert_eq!(p.paragraph_range(1), (1, 3));
    assert_eq!(p.paragraph_range(2), (2, 2));
    assert_eq!(p.paragraph_range(3), (3, 3));
    // A heading above a list is a parent too; a table row is not.
    let p = page("T", &["## Shop", "- milk", "| a | b |", "- eggs"]);
    assert_eq!(p.paragraph_range(1), (1, 2));
    assert_eq!(p.paragraph_range(3), (3, 3), "a table row");
    assert_eq!(p.paragraph_range(4), (4, 4), "no list directly below it");
    // A log note's header lines stand alone.
    let p = log_page();
    assert_eq!(p.paragraph_range(1), (1, 1));
    assert_eq!(p.paragraph_range(2), (2, 2));
    assert_eq!(p.paragraph_range(3), (3, 3));
    assert_eq!(p.paragraph_range(4), (4, 4));
}

#[test]
fn untitled_log_and_file_notes_go_by_their_files_name() {
    let mut log = Page::new_log(NodeId::from("l"), String::new());
    assert_eq!(log.title_hint(), None, "no file yet");
    log.set_log_input("./out/build.txt".into());
    assert_eq!(log.title_hint().as_deref(), Some("log: build.txt"));
    assert_eq!(log.shown_title(), "log: build.txt");
    let mut file = Page::new_file(NodeId::from("f"), String::new());
    file.set_log_input("/home/me/todo.md".into());
    assert_eq!(file.shown_title(), "todo.md");
    let titled = log_page();
    assert_eq!(
        (titled.title_hint(), titled.shown_title()),
        (None, "Build".into())
    );
}

#[test]
fn the_link_anchor_is_the_cursors_paragraph_key_but_never_the_title_or_an_empty_line() {
    let mut page = page("t", &["first", "", "  ", "third"]);
    // The title (line 0) is not an anchor: it links the whole note.
    page.set_cursor(at(0, 2));
    assert_eq!(page.link_anchor(), None, "title");
    // Empty paragraphs are not anchors either.
    page.set_cursor(at(2, 0));
    assert_eq!(page.link_anchor(), None, "empty");
    page.set_cursor(at(3, 0));
    assert_eq!(page.link_anchor(), None, "blank");
    // A paragraph with text is: its key names its line.
    page.set_cursor(at(1, 3));
    let key = page.link_anchor().expect("a paragraph");
    assert_eq!(key, page.key(1));
    assert_eq!(page.line_of(key), Some(1));
    page.set_cursor(at(4, 0));
    let key = page.link_anchor().expect("the last paragraph");
    assert_eq!(page.line_of(key), Some(4));
    // The anchor follows the paragraph through an edit: splitting the
    // line at the cursor moves the key to the new line with the text.
    page.set_cursor(at(1, 0));
    let key = page.link_anchor().expect("before the split");
    page.apply(EditCommand::Newline, 90);
    assert_eq!(page.line_of(key), Some(2), "key moved with the text");
}

#[test]
fn a_log_notes_header_lines_are_not_link_anchors() {
    let mut p = log_page();
    let start = p.body_start();
    p.set_cursor(at(1, 0));
    assert_eq!(p.link_anchor(), None, "a header line");
    p.set_cursor(at(start, 0));
    assert_eq!(
        p.line_of(p.link_anchor().expect("the session's first line")),
        Some(start)
    );
}

#[test]
fn a_new_session_starts_with_the_default_contents() {
    let sessions = BTreeMap::from([(
        "2026-01-01T09:00:00Z".to_owned(),
        Session {
            name: None,
            text: "old".into(),
        },
    )]);
    let mut p = Page::from_log(
        NodeId::from("l"),
        "Tests".into(),
        Log::new("./t.log".into(), sessions, "#!/bin/sh\nexit".into()),
    );
    // The defaults are listed beside the sessions, and shown like one.
    p.show_log_session(log::DEFAULTS);
    assert_eq!(p.buffer().line(1), "(1) session:   input file: ./t.log");
    assert_eq!(
        p.buffer().line(2),
        format!("{DEFAULTS_TEXT}  [ ] executable?")
    );
    assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["#!/bin/sh", "exit"]);
    p.set_cursor(at(4, 4));
    p.insert(" 0");
    assert_eq!(p.log_defaults(), "#!/bin/sh\nexit 0");
    // Never live: the file holds the new session, which starts out
    // holding the defaults as edited.
    p.start_log_session("2026-02-01T00:00:00Z".into());
    assert_eq!(p.live_text().as_deref(), Some("#!/bin/sh\nexit 0"));
    assert_eq!(p.log_defaults(), "#!/bin/sh\nexit 0");
    assert!(p.set_live_text("ok"), "overwritten with output");
    assert_eq!(p.log_defaults(), "#!/bin/sh\nexit 0", "defaults unchanged");
    // A session that never held more than the defaults is not kept.
    p.end_log_session();
    p.start_log_session("2026-03-01T00:00:00Z".into());
    p.end_log_session();
    let saved = p.log_sessions();
    assert_eq!(
        saved.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            log::DEFAULTS,
            "2026-01-01T09:00:00Z",
            "2026-02-01T00:00:00Z"
        ]
    );
}

#[test]
fn a_log_note_can_be_made_executable_and_run() {
    let mut p = log_page();
    let time = "2026-01-01 09:00:00 UTC";
    let boxed = time.len() + 2;
    assert_eq!(p.log_links(2), [(boxed..boxed + 15, LogLink::Executable)]);
    assert!(!p.log_executable());
    p.set_log_executable(true);
    assert_eq!(
        p.buffer().line(2),
        format!("{time}  [x] executable?  Run  add shortcut")
    );
    let run = boxed + 15 + 2;
    assert_eq!(p.log_link_at(2, run + 1), Some(LogLink::Run));
    assert_eq!(p.log_link_at(2, boxed), Some(LogLink::Executable));
    // The line is locked like the time.
    let before = p.buffer().lines().to_vec();
    p.set_cursor(at(2, run));
    p.insert("x");
    assert_eq!(p.buffer().lines(), before);
    // Kept across sessions, and the body starts where it did.
    p.start_log_session("2026-02-01T00:00:00Z".into());
    assert!(p
        .buffer()
        .line(2)
        .ends_with("[x] executable?  Run  add shortcut"));
    assert_eq!(p.body_start(), 3);
    p.set_log_executable(false);
    assert!(p.buffer().line(2).ends_with("[ ] executable?"));
    // File notes have no time line, so no checkbox.
    let mut file = Page::new_file(NodeId::from("f"), "F".into());
    file.set_log_executable(true);
    assert!(!file.log_executable());
}

#[test]
fn an_executable_log_note_shows_its_shortcuts_as_links() {
    let mut p = log_page();
    let time = "2026-01-01 09:00:00 UTC";
    assert!(!p.set_log_shortcuts(vec!["F5".into()]) || !p.log_executable());
    assert!(p.buffer().line(2).ends_with("[ ] executable?"), "hidden");
    p.set_log_executable(true);
    assert_eq!(
        p.buffer().line(2),
        format!("{time}  [x] executable?  Run  F5 delete  add shortcut")
    );
    assert!(!p.set_log_shortcuts(vec!["F5".into()]), "unchanged");
    p.set_log_shortcuts(vec!["F5".into(), "Ctrl+Alt+B".into()]);
    let line = p.buffer().line(2).to_owned();
    assert_eq!(
        line,
        format!("{time}  [x] executable?  Run  F5 delete  Ctrl+Alt+B delete  add shortcut")
    );
    let col = |s: &str| line.find(s).unwrap();
    assert_eq!(p.log_link_at(2, col("F5")), Some(LogLink::Shortcut(0)));
    assert_eq!(
        p.log_link_at(2, col("Ctrl+Alt+B") + 3),
        Some(LogLink::Shortcut(1))
    );
    assert_eq!(
        p.log_link_at(2, col("F5 delete") + 3),
        Some(LogLink::DeleteShortcut(0))
    );
    assert_eq!(
        p.log_link_at(2, col("B delete") + 2),
        Some(LogLink::DeleteShortcut(1))
    );
    assert_eq!(
        p.log_link_at(2, col("add shortcut")),
        Some(LogLink::AddShortcut)
    );
    assert_eq!(p.log_link_at(2, col("  add") + 1), None, "between links");
    assert_eq!(p.log_shortcuts().len(), 2);
    // The line stays locked.
    let before = p.buffer().lines().to_vec();
    p.set_cursor(at(2, col("add")));
    p.insert("x");
    assert_eq!(p.buffer().lines(), before);
}

#[test]
fn tab_nests_a_list_item_and_shift_tab_unnests_it() {
    let mut p = page("T", &["- milk", "- eggs", "plain"]);
    p.set_cursor(at(2, 4));
    p.apply(EditCommand::NextCell, 80);
    assert_eq!(p.buffer().line(2), "  - eggs");
    assert_eq!(p.cursor(), at(2, 6), "the cursor stays on its text");
    p.apply(EditCommand::NextCell, 80);
    assert_eq!(p.buffer().line(2), "    - eggs");
    // Enter keeps the nesting.
    p.set_cursor(at(2, 10));
    p.apply(EditCommand::Newline, 80);
    assert_eq!(p.buffer().line(3), "    - ");
    p.set_cursor(at(2, 10));
    p.apply(EditCommand::PreviousCell, 80);
    assert_eq!(p.buffer().line(2), "  - eggs");
    assert_eq!(p.cursor(), at(2, 8));
    // One undo step each.
    p.apply(EditCommand::Undo, 80);
    assert_eq!(p.buffer().line(2), "    - eggs");
    // At the left edge Shift+Tab does nothing; plain text ignores both.
    p.set_cursor(at(1, 3));
    p.apply(EditCommand::PreviousCell, 80);
    assert_eq!(p.buffer().line(1), "- milk");
    p.set_cursor(at(4, 2));
    p.apply(EditCommand::NextCell, 80);
    assert_eq!(p.buffer().line(4), "plain");
}

#[test]
fn shift_tab_takes_away_what_spaces_there_are() {
    let mut p = page("T", &[" 1. one", "   - [ ] two"]);
    p.set_cursor(at(1, 1));
    p.apply(EditCommand::PreviousCell, 80);
    assert_eq!(p.buffer().line(1), "1. one");
    assert_eq!(p.cursor(), at(1, 0));
    p.set_cursor(at(2, 12));
    p.apply(EditCommand::PreviousCell, 80);
    assert_eq!(p.buffer().line(2), " - [ ] two");
    assert_eq!(p.cursor(), at(2, 10));
}

#[test]
fn tab_nests_every_selected_list_item() {
    let mut p = page("T", &["- a", "between", "- b", "- c"]);
    p.set_cursor(at(1, 1));
    p.buffer.move_to(at(3, 3), true);
    p.apply(EditCommand::NextCell, 80);
    assert_eq!(
        p.buffer().lines(),
        ["T", "  - a", "between", "  - b", "- c"]
    );
    assert_eq!(p.buffer().selection(), Some((at(1, 3), at(3, 5))));
    p.apply(EditCommand::PreviousCell, 80);
    assert_eq!(p.buffer().lines(), ["T", "- a", "between", "- b", "- c"]);
    assert_eq!(p.buffer().selection(), Some((at(1, 1), at(3, 3))));
}

#[test]
fn tab_in_a_table_still_moves_between_cells() {
    let mut p = page("T", &["| a | b |", "|---|---|", "| 1 | 2 |"]);
    p.set_cursor(at(1, 2));
    p.apply(EditCommand::NextCell, 80);
    assert!(p.buffer().line(1).starts_with('|'));
    assert_ne!(p.cursor().col, 2);
}
