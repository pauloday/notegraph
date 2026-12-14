use super::*;

/// A canvas file in a fresh temporary folder holding `json`.
struct Fixture {
    dir: PathBuf,
    file: PathBuf,
}

impl Fixture {
    fn new(name: &str, json: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("notegraph-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.canvas");
        std::fs::write(&file, json).unwrap();
        Self { dir, file }
    }

    /// Runs `notegraph ARGS` on the file (`FILE` in `args` stands for
    /// it), with `input` as standard input.
    fn run(&self, args: &[&str], input: &str) -> Result<String, String> {
        let args: Vec<String> = args
            .iter()
            .map(|a| match *a {
                "FILE" => self.file.display().to_string(),
                a => a.to_owned(),
            })
            .collect();
        run(&args, &mut || input.to_owned())
    }

    fn ok(&self, args: &[&str]) -> String {
        self.run(args, "").unwrap()
    }

    fn canvas(&self) -> Canvas {
        Canvas::from_json(&std::fs::read_to_string(&self.file).unwrap()).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Two notes, arranged by hand: `a` (three paragraphs) and `b` (two).
const ARRANGED: &str = r#"{"nodes":[
    {"id":"a","type":"text","x":0,"y":0,"title":"Alpha","text":"one\ntwo\nthree"},
    {"id":"b","type":"text","x":640,"y":0,"title":"Beta","text":"x\ny"}],
  "edges":[],"notegraph":{"grid":{"width":640,"height":400},"open":["b"]}}"#;

fn page<'c>(canvas: &'c Canvas, name: &str) -> &'c Page {
    let id = find(&canvas.document, name).unwrap();
    canvas.document.page(&id).unwrap()
}

#[test]
fn note_add_places_a_note_beside_another_and_prints_its_id() {
    let f = Fixture::new("add", ARRANGED);
    let id = f.ok(&[
        "note", "add", "FILE", "--title", "Gamma", "--para", "first", "--near", "Alpha", "--color",
        "5", "--open",
    ]);
    let canvas = f.canvas();
    let gamma = page(&canvas, &id);
    assert_eq!(gamma.title(), "Gamma");
    assert_eq!(gamma.paragraphs().collect::<Vec<_>>(), ["first"]);
    assert_eq!(gamma.color(), Some("5"));
    // Right of Alpha is Beta's cell, so the nearest free one.
    let cell = gamma.cell().unwrap();
    assert_ne!(cell, Cell { col: 1, row: 0 });
    assert!(cell.col.abs() + cell.row.abs() <= 2, "{cell:?}");
    assert_eq!(canvas.open[0].as_str(), id);
    // Titles are unique, ids too.
    let taken = f.run(&["note", "add", "FILE", "--title", " gamma "], "");
    assert!(taken.unwrap_err().contains("already titled"));
    let reused = f.run(
        &["note", "add", "FILE", "--title", "Delta", "--id", "a"],
        "",
    );
    assert!(reused.unwrap_err().contains("taken"));
}

#[test]
fn note_add_reads_paragraphs_from_stdin_and_leaves_an_unarranged_file_unarranged() {
    let f = Fixture::new(
        "stdin",
        r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"title":"A","text":""}],"edges":[]}"#,
    );
    f.run(
        &[
            "note", "add", "FILE", "--title", "B", "--id", "b", "--para", "p0", "--stdin",
        ],
        "p1\n\np3\n",
    )
    .unwrap();
    let canvas = f.canvas();
    let b = page(&canvas, "b");
    assert_eq!(b.paragraphs().collect::<Vec<_>>(), ["p0", "p1", "", "p3"]);
    assert!(!grid::arranged(&canvas.document), "laid out automatically");
}

#[test]
fn note_append_and_color_change_an_existing_note() {
    let f = Fixture::new("append", ARRANGED);
    f.ok(&[
        "link",
        "FILE",
        "--from",
        "Alpha",
        "--from-para",
        "2",
        "--to",
        "Beta",
    ]);
    f.ok(&["note", "append", "FILE", "Alpha", "--para", "four"]);
    f.ok(&["note", "color", "FILE", "Alpha", "1"]);
    let canvas = f.canvas();
    let alpha = page(&canvas, "Alpha");
    assert_eq!(alpha.paragraphs().last(), Some("four"));
    assert_eq!(alpha.color(), Some("1"));
    let [link] = canvas.document.links() else {
        panic!("one link")
    };
    let line = canvas.document.line_of(&link.ends[0]).unwrap();
    assert_eq!(
        alpha.paragraph_index(line),
        Some(2),
        "the link kept its paragraph"
    );
    f.ok(&["note", "color", "FILE", "Alpha", "none"]);
    assert_eq!(page(&f.canvas(), "Alpha").color(), None);
    assert!(f
        .run(&["note", "color", "FILE", "Alpha", "red"], "")
        .is_err());
}

#[test]
fn link_joins_paragraphs_and_refuses_what_the_app_would_merge() {
    let f = Fixture::new("link", ARRANGED);
    f.ok(&[
        "link",
        "FILE",
        "--from",
        "a",
        "--from-para",
        "0",
        "--to",
        "Beta",
        "--to-para",
        "1",
        "--label",
        "because",
        "--color",
        "3",
    ]);
    // The same link again is fine.
    f.ok(&[
        "link",
        "FILE",
        "--from",
        "Beta",
        "--from-para",
        "1",
        "--to",
        "a",
        "--to-para",
        "0",
    ]);
    let canvas = f.canvas();
    let [link] = canvas.document.links() else {
        panic!("one link")
    };
    assert_eq!(
        (link.label.as_str(), link.color.as_deref()),
        ("because", Some("3"))
    );
    let err = |args: &[&str]| f.run(args, "").unwrap_err();
    // To another paragraph of the same note.
    assert!(err(&[
        "link",
        "FILE",
        "--from",
        "a",
        "--from-para",
        "0",
        "--to",
        "b",
        "--to-para",
        "0"
    ])
    .contains("at most one paragraph"));
    assert!(err(&["link", "FILE", "--from", "a", "--to", "Alpha"]).contains("itself"));
    assert!(err(&[
        "link",
        "FILE",
        "--from",
        "a",
        "--from-para",
        "9",
        "--to",
        "b"
    ])
    .contains("3 paragraphs"));
    assert!(err(&["link", "FILE", "--from", "nope", "--to", "b"]).contains("no note"));
    // A title link covers its paragraphs.
    f.ok(&[
        "link",
        "FILE",
        "--from",
        "a",
        "--from-para",
        "2",
        "--to",
        "b",
    ]);
    assert!(err(&["link", "FILE", "--from", "a", "--to", "b"]).contains("at most one"));
    assert_eq!(f.canvas().document.links().len(), 2, "nothing merged");
}

#[test]
fn tag_adds_the_tag_once_and_links_each_note() {
    let f = Fixture::new("tag", ARRANGED);
    f.ok(&["tag", "FILE", "Open questions", "Alpha", "Beta"]);
    f.ok(&["tag", "FILE", "open questions", "Alpha"]);
    let canvas = f.canvas();
    let tag = page(&canvas, "Open questions");
    assert!(tag.is_title_only());
    assert_eq!(canvas.document.links().len(), 2);
    assert_eq!(canvas.document.pages().len(), 3);
}

#[test]
fn log_and_file_add_make_notes_fed_from_files() {
    let f = Fixture::new("log", ARRANGED);
    let id = f
        .run(
            &[
                "log",
                "add",
                "FILE",
                "--title",
                "Run",
                "--input",
                "./logs/run.log",
                "--executable",
                "--defaults-stdin",
                "--id",
                "run",
            ],
            "{ echo hi; exit; } > \"$0\" 2>&1\n",
        )
        .unwrap();
    assert_eq!(id, "run");
    f.ok(&[
        "file",
        "add",
        "FILE",
        "--title",
        "Todo",
        "--input",
        "./TODO.md",
    ]);
    let canvas = f.canvas();
    let run = page(&canvas, "run");
    assert_eq!(run.log_defaults(), "{ echo hi; exit; } > \"$0\" 2>&1");
    assert!(run.log_executable());
    assert!(page(&canvas, "Todo").log().is_some());
    // Linked as a whole only.
    assert!(f
        .run(
            &[
                "link",
                "FILE",
                "--from",
                "run",
                "--from-para",
                "0",
                "--to",
                "a"
            ],
            ""
        )
        .unwrap_err()
        .contains("as a whole"));
    // A log note's file must not exist yet, and is its own.
    let again = f.run(
        &[
            "log",
            "add",
            "FILE",
            "--title",
            "Run 2",
            "--input",
            "./logs/run.log",
        ],
        "",
    );
    assert!(again.unwrap_err().contains("already uses"));
    std::fs::write(f.dir.join("there.log"), "").unwrap();
    let there = f.run(
        &[
            "log",
            "add",
            "FILE",
            "--title",
            "T",
            "--input",
            "./there.log",
        ],
        "",
    );
    assert!(there.unwrap_err().contains("already exists"));
}

#[test]
fn link_names_a_range_of_a_file_notes_lines() {
    let f = Fixture::new("lines", ARRANGED);
    f.ok(&[
        "file",
        "add",
        "FILE",
        "--title",
        "Lexer",
        "--input",
        "./lexer.rs",
        "--id",
        "lx",
    ]);
    f.ok(&[
        "link",
        "FILE",
        "--from",
        "a",
        "--from-para",
        "1",
        "--to",
        "Lexer",
        "--to-lines",
        "40-55",
        "--label",
        "see",
    ]);
    let canvas = f.canvas();
    let [link] = canvas.document.links() else {
        panic!("one link")
    };
    assert_eq!(link.lines_on(&NodeId::from("lx")), Lines::new(40, 55));
    assert_eq!(link.lines_on(&NodeId::from("a")), None);
    assert_eq!(
        canvas.document.line_of(&link.ends[1]),
        Some(0),
        "to the note"
    );
    let saved: serde_json::Value = serde_json::from_str(&canvas.to_json()).unwrap();
    let edge = &saved["edges"][0];
    assert_eq!(edge["toLines"], serde_json::json!([40, 55]));
    assert_eq!(edge.get("toParagraph"), None);
    // The same range again is fine; another from the same paragraph is not.
    f.ok(&[
        "link",
        "FILE",
        "--from",
        "a",
        "--from-para",
        "1",
        "--to",
        "lx",
        "--to-lines",
        "40-55",
    ]);
    let err = |args: &[&str]| f.run(args, "").unwrap_err();
    assert!(err(&[
        "link",
        "FILE",
        "--from",
        "a",
        "--from-para",
        "1",
        "--to",
        "lx",
        "--to-lines",
        "60",
    ])
    .contains("one range"));
    // Another paragraph can link another range.
    f.ok(&[
        "link",
        "FILE",
        "--from",
        "a",
        "--from-para",
        "2",
        "--to",
        "lx",
        "--to-lines",
        "60",
    ]);
    assert_eq!(f.canvas().document.links().len(), 2);
    assert!(err(&[
        "link",
        "FILE",
        "--from",
        "a",
        "--to",
        "b",
        "--to-lines",
        "1-2",
    ])
    .contains("not a file note"));
    assert!(err(&[
        "link",
        "FILE",
        "--from",
        "a",
        "--to",
        "lx",
        "--to-lines",
        "0-3",
    ])
    .contains("lines from 1"));
    assert!(err(&[
        "link",
        "FILE",
        "--from",
        "a",
        "--from-para",
        "0",
        "--from-lines",
        "1",
        "--to",
        "lx",
    ])
    .contains("can't both"));
}

#[test]
fn group_add_lays_its_notes_out_alone_in_free_space() {
    // A row of four notes; the group's notes are scattered among them.
    let f = Fixture::new(
        "group",
        r#"{"nodes":[
        {"id":"a","type":"text","x":0,"y":0,"title":"A","text":"p"},
        {"id":"b","type":"text","x":640,"y":0,"title":"B","text":"p"},
        {"id":"c","type":"text","x":1280,"y":0,"title":"C","text":"p"},
        {"id":"d","type":"text","x":1920,"y":0,"title":"D","text":"p"}],
      "edges":[],"notegraph":{"grid":{"width":640,"height":400}}}"#,
    );
    for (id, title) in [("x", "X"), ("y", "Y"), ("z", "Z")] {
        f.ok(&["note", "add", "FILE", "--title", title, "--id", id]);
    }
    f.ok(&[
        "link", "FILE", "--from", "x", "--to", "y", "--label", "then",
    ]);
    f.ok(&[
        "link", "FILE", "--from", "y", "--to", "z", "--label", "then",
    ]);
    let group = f.ok(&[
        "group", "add", "FILE", "--label", "Steps", "--kind", "column", "--color", "6", "--near",
        "D", "x", "y", "z",
    ]);
    let canvas = f.canvas();
    let doc = &canvas.document;
    let g = doc.group(&NodeId::from(group.as_str())).unwrap();
    assert_eq!(g.label.as_deref(), Some("Steps"));
    assert_eq!((g.kind, g.color.as_deref()), (GroupKind::Column, Some("6")));
    let mut members = grid::notes_in_group(doc, g);
    members.sort();
    assert_eq!(members, ["x", "y", "z"].map(NodeId::from), "exactly them");
    // A column, in the order given.
    let cell = |id: &str| doc.page(&NodeId::from(id)).unwrap().cell().unwrap();
    assert_eq!(cell("x").col, cell("z").col);
    assert_eq!(
        (cell("y").row - cell("x").row, cell("z").row - cell("y").row),
        (1, 1)
    );
    // Every note keeps a cell of its own.
    let cells = grid::cells(doc);
    let distinct: HashSet<Cell> = cells.values().copied().collect();
    assert_eq!(distinct.len(), cells.len());
    // A second group keeps clear of the first.
    let other = f.ok(&["group", "add", "FILE", "--label", "Two", "A", "B"]);
    let canvas = f.canvas();
    let doc = &canvas.document;
    let (one, two) = (
        doc.group(&NodeId::from(group.as_str())).unwrap(),
        doc.group(&NodeId::from(other.as_str())).unwrap(),
    );
    let apart = one.to.col < two.from.col
        || two.to.col < one.from.col
        || one.to.row < two.from.row
        || two.to.row < one.from.row;
    assert!(apart, "{one:?} {two:?}");
    assert_eq!(grid::notes_in_group(doc, two).len(), 2);
}

#[test]
fn freeform_groups_keep_linked_notes_together() {
    let f = Fixture::new("freeform", ARRANGED);
    f.ok(&["note", "add", "FILE", "--title", "C", "--id", "c"]);
    f.ok(&["link", "FILE", "--from", "a", "--to", "c"]);
    f.ok(&["group", "add", "FILE", "--label", "G", "a", "c"]);
    let canvas = f.canvas();
    let [g] = canvas.document.groups() else {
        panic!("one group")
    };
    let members = grid::notes_in_group(&canvas.document, g);
    assert_eq!(members.len(), 2);
    let cells: Vec<Cell> = members
        .iter()
        .map(|id| canvas.document.page(id).unwrap().cell().unwrap())
        .collect();
    let gap = (cells[0].col - cells[1].col).abs() + (cells[0].row - cells[1].row).abs();
    assert_eq!(gap, 1, "side by side");
}

#[test]
fn bad_commands_say_what_is_wrong() {
    let f = Fixture::new("bad", ARRANGED);
    let err = |args: &[&str]| f.run(args, "").unwrap_err();
    assert!(err(&["note", "add", "FILE"]).contains("--title"));
    assert!(err(&["note", "add", "FILE", "--title"]).contains("needs a value"));
    assert!(err(&["note", "add", "FILE", "--title", "Q", "extra"]).contains("unexpected"));
    assert!(err(&["note", "frob", "FILE"]).contains("unknown command"));
    assert!(err(&["group", "add", "FILE", "--label", "G", "--kind", "ring", "a"]).contains("kind"));
    assert!(err(&["note", "add", "/nonexistent/x.canvas", "--title", "Q"]).contains("cannot open"));
    assert!(is_command("note") && is_command("group") && !is_command("layout"));
}
