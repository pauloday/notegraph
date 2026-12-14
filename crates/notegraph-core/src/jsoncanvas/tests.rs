use super::*;

#[test]
fn the_open_and_edited_lists_save_capped_and_on_one_line() {
    let mut canvas = sample();
    // Pages must exist to be saved; open and edited list 15 of them.
    let mut document = Document::new();
    let mut ids = Vec::new();
    for i in 0..15 {
        let id = document.create_page();
        document.page_mut(&id).unwrap().insert(&format!("page {i}"));
        ids.push(id);
    }
    canvas.document = document;
    canvas.open = ids.clone();
    canvas.edited = ids;
    let json = canvas.to_json();
    let open_line = json.lines().find(|l| l.contains("\"open\":")).unwrap();
    // Two quotes around the key plus two per element.
    assert_eq!((open_line.matches('"').count() - 2) / 2, 10, "capped at 10");
    assert!(json.lines().filter(|l| l.contains("\"open\":")).count() == 1);
    assert_eq!(
        json.lines().filter(|l| l.contains("\"edited\":")).count(),
        1
    );
    // Still valid JSON, and loads back capped.
    let loaded = Canvas::from_json(&json).unwrap();
    assert_eq!(loaded.open.len(), 10);
}

fn sample() -> Canvas {
    let mut document = Document::new();
    let root = document.pages()[0].id().clone();
    let page = document.page_mut(&root).unwrap();
    page.insert("Root\nfirst thought\nsecond thought");
    let child = document.create_linked_page(&root, 2).unwrap();
    document.page_mut(&child).unwrap().insert("Child\nbody");
    let second = document.create_linked_page(&root, 2).unwrap();
    document.page_mut(&second).unwrap().insert("Second child");
    let link = document.add_link((&root, 1), (&child, 1), "").unwrap();
    document.set_label(link, "because");
    Canvas {
        open: vec![child.clone(), root],
        edited: vec![child],
        ..Canvas::new(document)
    }
}

fn titles<'d>(doc: &'d Document, page: &NodeId, line: usize) -> Vec<(&'d str, usize)> {
    doc.connections(page, line)
        .iter()
        .map(|c| (doc.page(&c.page).unwrap().title(), c.line))
        .collect()
}

/// The worked example in `docs/AGENT_NOTES.md` reads as the guide
/// says, before and after the agent's turn: every edge a link between
/// the paragraphs it names, log notes with their default contents and
/// sessions, a file note, the tag a title only, red notes answered and
/// turned green, and the group round exactly the notes it was given.
#[test]
fn the_agent_guides_example_reads_as_described() {
    let before =
        Canvas::from_json(include_str!("../../../../docs/examples/agent-input.canvas")).unwrap();
    let canvas =
        Canvas::from_json(include_str!("../../../../docs/examples/agent-reply.canvas")).unwrap();
    for (canvas, links) in [(&before, 8), (&canvas, 23)] {
        assert!(canvas.extra_edges.is_empty(), "every edge is a link");
        assert_eq!(canvas.document.links().len(), links, "none merged");
    }
    let doc = &canvas.document;
    let page = |id: &str| doc.page(&NodeId::from(id)).unwrap();
    let text = |id: &str, line: usize| page(id).buffer().line(line).to_owned();
    let ends = |link: &Link| {
        link.ends
            .clone()
            .map(|end| (end.page.as_str().to_owned(), doc.line_of(&end).unwrap()))
    };
    let joined = |a: (&str, usize), b: (&str, usize)| {
        doc.links().iter().any(|link| {
            let [x, y] = ends(link);
            let (a, b) = ((a.0.to_owned(), a.1), (b.0.to_owned(), b.1));
            (x == a && y == b) || (x == b && y == a)
        })
    };
    // Paragraph 2 of the user's note is line 3; a colored edge asks
    // about it and the red question, and the reply answers both.
    assert_eq!(
        text("goal", 3),
        "Suspect: dates are parsed with a regex on every row."
    );
    assert!(joined(("linear", 0), ("goal", 3)));
    assert!(joined(("reply-2", 1), ("goal", 3)));
    assert!(joined(("reply-2", 1), ("linear", 0)));
    assert!(joined(("reply-2", 0), ("reply-1", 0)), "replies chained");
    // Red notes the reply answers are green.
    for id in ["linear", "slowest"] {
        assert_eq!(
            before.document.page(&NodeId::from(id)).unwrap().color(),
            Some("1")
        );
        assert_eq!(page(id).color(), Some("4"));
    }
    // Last turn's green note is plain again.
    let covered = NodeId::from("covered");
    assert_eq!(before.document.page(&covered).unwrap().color(), Some("4"));
    assert_eq!(page("covered").color(), None);
    // The log note the user ran holds its script and its output; the
    // new one only its script, which it shows until it first runs.
    let tests = page("tests").log().unwrap();
    assert!(tests
        .defaults()
        .starts_with("# Click Run, or: sh ./logs/tests.log"));
    assert!(page("profile").log_executable(), "with a Run link");
    assert_eq!(tests.runs().count(), 1);
    let profile = page("profile");
    assert_eq!(profile.log().unwrap().shown.as_deref(), Some(log::DEFAULTS));
    assert!(profile.paragraphs().any(|p| p == "} > \"$0\" 2>&1"));
    assert!(page("importer").log().unwrap().kind == log::Kind::File);
    assert!(page("open-q").is_title_only());
    let [group] = doc.groups() else {
        panic!("one group")
    };
    assert_eq!(group.kind, GroupKind::Column);
    let mut members = grid::notes_in_group(doc, group);
    members.sort();
    assert_eq!(
        members,
        ["cost", "fix-q", "risk"].map(NodeId::from).to_vec(),
        "exactly the notes given, no others"
    );
    assert_eq!(canvas.open[0].as_str(), "reply-2");
}

#[test]
fn unknown_notegraph_fields_survive_a_load_and_save() {
    let json = r#"{"nodes":[],"edges":[],
        "notegraph":{"open":[],"future":{"x":1},"grid":{"width":640,"height":400}}}"#;
    let canvas = Canvas::from_json(json).unwrap();
    let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
    assert_eq!(saved["notegraph"]["future"], json!({"x": 1}));
    assert!(saved["notegraph"]["open"].is_array(), "its own fields too");
}

#[test]
fn groups_round_trip_round_their_cells_keeping_unknown_fields() {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root\none");
    doc.create_linked_page(&root, 1).unwrap();
    let (id, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 1, row: 0 });
    doc.set_group_color(&id, Some("4".into()));
    doc.set_group_background(&id, Some(Wallpaper::Marble));
    doc.set_group_label(&id, Some("Ideas".into()));
    let json = Canvas::new(doc).to_json();
    let mut value: Value = serde_json::from_str(&json).unwrap();
    let nodes = value["nodes"].as_array_mut().unwrap();
    assert_eq!(nodes[0]["type"], "group", "groups come first");
    nodes[0]["label"] = json!("Ideas");
    let loaded = Canvas::from_json(&value.to_string()).unwrap();
    let group = &loaded.document.groups()[0];
    assert_eq!(
        (group.from, group.to),
        (Cell { col: 0, row: 0 }, Cell { col: 1, row: 0 })
    );
    assert_eq!(group.color.as_deref(), Some("4"));
    assert_eq!(group.background, Some(Wallpaper::Marble));
    assert_eq!(group.label.as_deref(), Some("Ideas"));
    assert_eq!(value["nodes"][0]["notegraphBackground"], "marble");
    let again: Value = serde_json::from_str(&loaded.to_json()).unwrap();
    assert_eq!(again["nodes"][0]["label"], "Ideas");
    assert_eq!(again["nodes"][0]["x"], value["nodes"][0]["x"]);
    assert_eq!(again["nodes"][0]["height"], value["nodes"][0]["height"]);
}

#[test]
fn a_resized_notes_flag_and_dimensions_round_trip() {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root\none\ntwo");
    let a = doc.create_linked_page(&root, 1).unwrap();
    doc.page_mut(&a).unwrap().insert("A");
    grid::move_note(&mut doc, &a, Cell { col: 2, row: 0 });
    doc.page_mut(&root)
        .unwrap()
        .set_dimensions(Some((900, 300)));
    let json = Canvas::new(doc).to_json();
    let value: Value = serde_json::from_str(&json).unwrap();
    let node = value["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == root.as_str())
        .unwrap();
    assert_eq!(node["notegraphDimensions"], json!(true), "the flag");
    assert_eq!(node["width"], json!(900), "the size is the node's own");
    assert_eq!(node["height"], json!(300));
    let other = value["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == a.as_str())
        .unwrap();
    assert!(
        other.get("notegraphDimensions").is_none(),
        "unresized: no flag"
    );
    let loaded = Canvas::from_json(&json).unwrap();
    let page = loaded.document.page(&root).unwrap();
    assert_eq!(page.dimensions(), Some((900, 300)));
    assert_eq!(page.cell(), Some(Cell { col: 0, row: 0 }), "the cell stays");
    assert_eq!(loaded.document.page(&a).unwrap().dimensions(), None);
    // Writes back the same.
    let again: Value = serde_json::from_str(&loaded.to_json()).unwrap();
    let node = again["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == root.as_str())
        .unwrap();
    assert_eq!(node["notegraphDimensions"], json!(true));
    assert_eq!(node["width"], json!(900));
    assert_eq!(node["height"], json!(300));
    // Clearing the size drops the flag; a flag without valid
    // dimensions reads as unresized.
    let mut doc = loaded.document;
    doc.page_mut(&root).unwrap().set_dimensions(None);
    let plain: Value = serde_json::from_str(&Canvas::new(doc).to_json()).unwrap();
    let node = plain["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == root.as_str())
        .unwrap();
    assert!(node.get("notegraphDimensions").is_none());
    let mut value: Value = serde_json::from_str(&json).unwrap();
    value["nodes"][0]["width"] = json!(-5);
    let loaded = Canvas::from_json(&value.to_string()).unwrap();
    assert_eq!(
        loaded.document.page(&root).unwrap().dimensions(),
        None,
        "invalid dimensions are ignored"
    );
}

#[test]
fn group_fields_set_through_the_grid_api_round_trip() {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root\none");
    let (id, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 0, row: 0 });
    grid::set_group_label(&mut doc, &id, Some("Solo".into()));
    grid::set_group_color(&mut doc, &id, Some("2".into()));
    let canvas = Canvas::new(doc);
    let json = canvas.to_json();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["nodes"][0]["type"], "group");
    assert_eq!(value["nodes"][0]["label"], "Solo");
    assert_eq!(value["nodes"][0]["color"], "2");
    let loaded = Canvas::from_json(&json).unwrap();
    let group = &loaded.document.groups()[0];
    assert_eq!(group.label.as_deref(), Some("Solo"));
    assert_eq!(group.color.as_deref(), Some("2"));
    assert_eq!(grid::notes_in_group(&loaded.document, group), vec![root]);
    // A blank label clears it through the same API, and saves clear.
    let mut doc = loaded.document;
    grid::set_group_label(&mut doc, &id, Some("  ".into()));
    assert_eq!(doc.group(&id).unwrap().label, None);
    let value: Value = serde_json::from_str(&Canvas::new(doc).to_json()).unwrap();
    assert!(value["nodes"][0].get("label").is_none());
}

#[test]
fn group_kinds_round_trip_and_missing_or_unknown_read_as_freeform() {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root\none");
    let (id, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 1, row: 1 });
    // The default kind is left out of the file, so old files load
    // the same way.
    let value: Value = serde_json::from_str(&Canvas::new(doc.clone()).to_json()).unwrap();
    assert!(
        value["nodes"][0].get("notegraphKind").is_none(),
        "freeform is not written"
    );
    assert_eq!(
        Canvas::from_json(&Canvas::new(doc.clone()).to_json())
            .unwrap()
            .document
            .group(&id)
            .unwrap()
            .kind,
        grid::GroupKind::Freeform
    );
    // Each kind is written under its name and reads back.
    for kind in grid::GroupKind::ALL {
        let mut doc = doc.clone();
        grid::set_group_kind(&mut doc, &id, kind);
        let json = Canvas::new(doc).to_json();
        let value: Value = serde_json::from_str(&json).unwrap();
        match kind.name() {
            Some(name) => assert_eq!(value["nodes"][0]["notegraphKind"], name),
            None => assert!(value["nodes"][0].get("notegraphKind").is_none()),
        }
        let loaded = Canvas::from_json(&json).unwrap();
        let group = loaded.document.group(&id).unwrap();
        assert_eq!(group.kind, kind);
        assert_eq!(
            grid::notes_in_group(&loaded.document, group),
            vec![root.clone()]
        );
    }
    // A file from before kinds existed (or a newer build's unknown
    // kind) reads as freeform.
    let old = r#"{"nodes":[
        {"id":"g","type":"group","x":-120,"y":-60,"width":1160,"height":400},
        {"id":"a","type":"text","x":0,"y":0,"width":400,"height":60,"title":"A","text":""},
        {"id":"b","type":"text","x":640,"y":0,"width":400,"height":60,"title":"B","text":""}],
        "edges":[],"notegraph":{"grid":{"width":640,"height":400}}}"#;
    let canvas = Canvas::from_json(old).unwrap();
    assert_eq!(
        canvas.document.groups()[0].kind,
        grid::GroupKind::Freeform,
        "no notegraphKind: the default"
    );
    let mut weird = serde_json::from_str::<Value>(old).unwrap();
    weird["nodes"][0]["notegraphKind"] = json!("spiral");
    let canvas = Canvas::from_json(&weird.to_string()).unwrap();
    assert_eq!(
        canvas.document.groups()[0].kind,
        grid::GroupKind::Freeform,
        "an unknown kind: the default"
    );
}

#[test]
fn note_and_group_borders_round_trip_and_missing_or_unknown_read_as_unset() {
    use crate::settings::BorderTheme;
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root\none");
    let (id, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 1, row: 1 });
    // Every theme writes under its name and reads back, on notes and
    // groups alike.
    for theme in BorderTheme::ALL {
        let mut doc = doc.clone();
        doc.page_mut(&root).unwrap().set_border(Some(theme));
        doc.set_group_border(&id, Some(theme));
        let json = Canvas::new(doc).to_json();
        let value: Value = serde_json::from_str(&json).unwrap();
        let nodes = value["nodes"].as_array().unwrap();
        let group_node = nodes.iter().find(|n| n["type"] == "group").unwrap();
        let note_node = nodes.iter().find(|n| n["type"] == "text").unwrap();
        assert_eq!(group_node["notegraphBorder"], theme.name());
        assert_eq!(note_node["notegraphBorder"], theme.name());
        let loaded = Canvas::from_json(&json).unwrap();
        assert_eq!(loaded.document.page(&root).unwrap().border(), Some(theme));
        assert_eq!(loaded.document.group(&id).unwrap().border, Some(theme));
    }
    doc.page_mut(&root)
        .unwrap()
        .set_border(Some(BorderTheme::Square));
    doc.set_group_border(&id, Some(BorderTheme::Square));
    let json = Canvas::new(doc).to_json();
    let value: Value = serde_json::from_str(&json).unwrap();
    let nodes = value["nodes"].as_array().unwrap();
    let group_node = nodes.iter().find(|n| n["type"] == "group").unwrap();
    let note_node = nodes.iter().find(|n| n["type"] == "text").unwrap();
    assert_eq!(group_node["notegraphBorder"], "square");
    assert_eq!(note_node["notegraphBorder"], "square");
    let loaded = Canvas::from_json(&json).unwrap();
    assert_eq!(
        loaded.document.page(&root).unwrap().border(),
        Some(BorderTheme::Square)
    );
    assert_eq!(
        loaded.document.group(&id).unwrap().border,
        Some(BorderTheme::Square)
    );
    // Absent or unknown reads as unset; clearing is not written.
    let mut weird: Value = serde_json::from_str(&json).unwrap();
    for node in weird["nodes"].as_array_mut().unwrap() {
        node["notegraphBorder"] = json!("spiral");
    }
    let loaded = Canvas::from_json(&weird.to_string()).unwrap();
    assert_eq!(loaded.document.page(&root).unwrap().border(), None);
    assert_eq!(loaded.document.group(&id).unwrap().border, None);
    let mut doc = loaded.document;
    doc.page_mut(&root).unwrap().set_border(None);
    doc.set_group_border(&id, None);
    let value: Value = serde_json::from_str(&Canvas::new(doc).to_json()).unwrap();
    for node in value["nodes"].as_array().unwrap() {
        assert!(
            node.get("notegraphBorder").is_none(),
            "unset is not written"
        );
    }
}

#[test]
fn groups_saved_with_the_old_row_gap_keep_their_cells() {
    // Rows were 80 apart and groups had 20 to spare above and below:
    // a group round cells (0, 0) to (1, 1) of 60-tall notes.
    let json = r#"{"nodes":[
        {"id":"g","type":"group","x":-60,"y":-20,"width":1160,"height":240},
        {"id":"a","type":"text","x":0,"y":0,"width":400,"height":60,"title":"A","text":""},
        {"id":"b","type":"text","x":640,"y":140,"width":400,"height":60,"title":"B","text":""}],
        "edges":[],"notegraph":{"grid":{"width":640,"height":140}}}"#;
    let canvas = Canvas::from_json(json).unwrap();
    let group = &canvas.document.groups()[0];
    assert_eq!(
        (group.from, group.to),
        (Cell { col: 0, row: 0 }, Cell { col: 1, row: 1 })
    );
}

#[test]
fn groups_without_a_notegraph_grid_are_kept_as_they_are() {
    let json = r#"{"nodes":[{"id":"g","type":"group","x":5,"y":6,"width":7,"height":8},
        {"id":"a","type":"text","x":0,"y":0,"width":400,"height":60,"text":"A"}],"edges":[]}"#;
    let canvas = Canvas::from_json(json).unwrap();
    assert!(canvas.document.groups().is_empty());
    let out: Value = serde_json::from_str(&canvas.to_json()).unwrap();
    let group = out["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "g")
        .unwrap();
    assert_eq!(group["x"], 5);
}

#[test]
fn settings_are_optional_and_round_trip() {
    let json = sample().to_json();
    assert!(!json.contains("\"settings\""), "no settings, no object");
    assert!(Canvas::from_json(&json).unwrap().settings.is_empty());

    let mut canvas = sample();
    canvas.settings = serde_json::from_value(json!({"font_size": 20, "font": "Hack"})).unwrap();
    let loaded = Canvas::from_json(&canvas.to_json()).unwrap();
    assert_eq!(loaded.settings, canvas.settings);
    let mut top: Value = serde_json::from_str(&canvas.to_json()).unwrap();
    assert_eq!(top["settings"]["font_size"], 20);
    top["settings"] = json!(3);
    assert!(Canvas::from_json(&top.to_string()).is_err());
}

#[test]
fn round_trips_pages_links_labels_and_order() {
    let original = sample();
    let loaded = Canvas::from_json(&original.to_json()).unwrap();

    assert_eq!(loaded.open, original.open);
    assert_eq!(loaded.edited, original.edited);
    let doc = &loaded.document;
    let root = &doc.pages()[0];
    assert_eq!(root.title(), "Root");
    let paragraphs: Vec<_> = root.paragraphs().collect();
    assert_eq!(paragraphs, ["first thought", "second thought"]);
    assert_eq!(titles(doc, root.id(), 1), [("Child", 1)]);
    assert_eq!(
        titles(doc, root.id(), 2),
        [("Second child", 0), ("Child", 0)],
        "title-only pages first"
    );
    let labels: Vec<&str> = doc.links().iter().map(|l| l.label.as_str()).collect();
    assert_eq!(labels, ["", "", "because"]);
}

#[test]
fn an_edge_from_a_page_to_itself_is_not_a_link() {
    let mut json: Value = serde_json::from_str(&sample().to_json()).unwrap();
    let id = json["nodes"][0]["id"].clone();
    let edge = serde_json::json!({
        "id": "self", "fromNode": id, "toNode": id, "toParagraph": 1,
    });
    json["edges"].as_array_mut().unwrap().push(edge);
    let loaded = Canvas::from_json(&json.to_string()).unwrap();
    assert_eq!(loaded.document.links().len(), 3);
    let saved: Value = serde_json::from_str(&loaded.to_json()).unwrap();
    let kept = saved["edges"].as_array().unwrap();
    assert!(kept.iter().any(|e| e["id"] == "self"), "kept verbatim");
}

#[test]
fn writes_spec_fields_and_extensions() {
    let json: Value = serde_json::from_str(&sample().to_json()).unwrap();
    let node = &json["nodes"][0];
    for key in ["id", "type", "x", "y", "width", "height", "text"] {
        assert!(node.get(key).is_some(), "node is missing {key}");
    }
    assert_eq!(node["title"], "Root");
    assert_eq!(node["text"], "first thought\nsecond thought");

    let edge = &json["edges"][0];
    assert_eq!(edge["fromNode"], node["id"]);
    assert_eq!(edge["fromParagraph"], 1);
    assert!(edge.get("toParagraph").is_none(), "a whole-page end");
    assert_eq!(edge["fromSide"], "right");
    let labelled = &json["edges"][2];
    assert_eq!(labelled["toParagraph"], 0);
    assert_eq!(labelled["label"], "because");
}

#[test]
fn the_session_is_kept_under_notegraph_state_only_when_not_fresh() {
    use crate::session::View;
    let fresh = sample();
    let value: Value = serde_json::from_str(&fresh.to_json()).unwrap();
    assert!(value["notegraph"].get("state").is_none(), "nothing to keep");

    let mut canvas = sample();
    canvas.session.view = View::Map;
    canvas.session.cursor = Some(crate::Cursor { line: 1, col: 4 });
    let json = canvas.to_json();
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["notegraph"]["state"]["view"], "map");
    let back = Canvas::from_json(&json).unwrap();
    assert_eq!(back.session, canvas.session);
}

#[test]
fn foreign_content_is_preserved() {
    let json = r#"{
        "nodes": [
            {"id": "a", "type": "text", "x": 5, "y": 5, "width": 10, "height": 10,
             "text": "line one\nline two", "color": "4", "subjects": ["s"]},
            {"id": "b", "type": "text", "x": 0, "y": 0, "width": 1, "height": 1,
             "title": "B"},
            {"id": "g", "type": "group", "x": 0, "y": 0, "width": 1, "height": 1}
        ],
        "edges": [
            {"id": "e", "fromNode": "a", "toNode": "g"},
            {"id": "x", "fromNode": "a", "toNode": "b", "color": "1"}
        ],
        "custom": true
    }"#;
    let canvas = Canvas::from_json(json).unwrap();
    let page = &canvas.document.pages()[0];
    assert_eq!(page.title(), "");
    assert_eq!(page.paragraphs().count(), 2);
    assert_eq!(canvas.document.links().len(), 1, "a page-to-page edge");

    let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
    assert_eq!(saved["nodes"][0]["color"], "4");
    assert_eq!(saved["nodes"][0]["subjects"], json!(["s"]));
    assert_eq!(saved["nodes"][0]["text"], "line one\nline two");
    assert!(saved["nodes"][0].get("title").is_none());
    assert_eq!(saved["nodes"][2]["type"], "group");
    let link = &saved["edges"][0];
    assert_eq!((&link["id"], &link["color"]), (&json!("x"), &json!("1")));
    assert!(link.get("fromParagraph").is_none());
    assert_eq!(saved["edges"][1]["id"], "e");
    assert_eq!(saved["custom"], true);
    // Colors are read into the notes and links, and written back.
    assert_eq!(page.color(), Some("4"));
    assert_eq!(canvas.document.links()[0].color.as_deref(), Some("1"));
}

#[test]
fn empty_canvas_gets_one_page() {
    let canvas = Canvas::from_json("{}").unwrap();
    assert_eq!(canvas.document.pages().len(), 1);
}

#[test]
fn rejects_non_canvas_json() {
    assert!(Canvas::from_json("[1, 2]").is_err());
    assert!(Canvas::from_json(r#"{"nodes": 3}"#).is_err());
    assert!(Canvas::from_json("not json").is_err());
}

#[test]
fn notes_arranged_by_hand_keep_their_cells_through_the_file() {
    let mut canvas = sample();
    let unarranged: Value = serde_json::from_str(&canvas.to_json()).unwrap();
    assert!(unarranged["notegraph"].get("grid").is_none());
    let reread = Canvas::from_json(&canvas.to_json()).unwrap();
    assert!(!grid::arranged(&reread.document), "laid out, not arranged");

    let child = canvas.document.pages()[1].id().clone();
    grid::move_note(&mut canvas.document, &child, Cell { col: 3, row: 4 });
    let json = canvas.to_json();
    let value: Value = serde_json::from_str(&json).unwrap();
    let grid = &value["notegraph"]["grid"];
    let (width, height) = (
        grid["width"].as_i64().unwrap(),
        grid["height"].as_i64().unwrap(),
    );
    assert_eq!(width, NODE_WIDTH + COLUMN_GAP);
    let node = value["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == json!(child.as_str()))
        .unwrap();
    assert_eq!(
        (node["x"].as_i64(), node["y"].as_i64()),
        (Some(3 * width), Some(4 * height))
    );
    // Rows are taller than any node, so none overlap in other viewers.
    let tallest = value["nodes"].as_array().unwrap().iter();
    assert!(tallest
        .map(|n| n["height"].as_i64().unwrap())
        .all(|h| h < height));

    let reread = Canvas::from_json(&json).unwrap();
    assert_eq!(grid::cells(&reread.document), grid::cells(&canvas.document));
    assert_eq!(
        reread.document.page(&child).unwrap().cell(),
        Some(Cell { col: 3, row: 4 })
    );
}

#[test]
fn layout_puts_linked_pages_in_the_next_column() {
    let canvas = sample();
    let positions = layout(&canvas.document);
    let root = canvas.document.pages()[0].id();
    let child = canvas.document.pages()[1].id();
    assert_eq!(positions[root].x, 0);
    assert_eq!(positions[child].x, NODE_WIDTH + COLUMN_GAP);
    assert_eq!(positions[child].y, positions[root].y);
}

#[test]
fn layout_with_uses_the_given_heights() {
    let canvas = sample();
    let positions = layout_with(&canvas.document, 300, |_| 10);
    let pages = canvas.document.pages();
    let (root, child, second) = (pages[0].id(), pages[1].id(), pages[2].id());
    assert_eq!((positions[root].width, positions[root].height), (300, 10));
    assert_eq!(positions[child].x, 300 + COLUMN_GAP);
    assert_eq!(positions[child].y, 0);
    assert_eq!(positions[second].y, 10 + ROW_GAP);
}

#[test]
fn layout_stacks_children_in_link_order_whichever_end_they_are() {
    let mut document = Document::new();
    let root = document.pages()[0].id().clone();
    document.page_mut(&root).unwrap().insert("Root\none\ntwo");
    let first = document.create_linked_page(&root, 1).unwrap();
    let second = document.create_page();
    document
        .page_mut(&second)
        .unwrap()
        .insert("Second\nto root");
    // Linked from the child's end, and a link of the root to itself.
    document.add_link((&second, 1), (&root, 2), "");
    document.add_link((&root, 1), (&root, 2), "");

    let positions = layout_with(&document, 100, |_| 10);
    let column = 100 + COLUMN_GAP;
    assert_eq!((positions[&root].x, positions[&root].y), (0, 0));
    assert_eq!((positions[&first].x, positions[&first].y), (column, 0));
    assert_eq!(
        (positions[&second].x, positions[&second].y),
        (column, 10 + ROW_GAP),
        "below the first child"
    );
}

#[test]
fn layout_handles_cycles_and_separate_trees() {
    let mut document = Document::new();
    let a = document.pages()[0].id().clone();
    document.page_mut(&a).unwrap().insert("A\nto b");
    let b = document.create_linked_page(&a, 1).unwrap();
    document.page_mut(&b).unwrap().insert("B\nback to a");
    document.add_link((&b, 1), (&a, 0), "");
    let lone = document.create_page();

    let positions = layout(&document);
    assert_eq!(positions.len(), 3);
    let rects = [positions[&a], positions[&b], positions[&lone]];
    for (i, r) in rects.iter().enumerate() {
        for s in &rects[i + 1..] {
            let apart = r.x + r.width <= s.x
                || s.x + s.width <= r.x
                || r.y + r.height <= s.y
                || s.y + s.height <= r.y;
            assert!(apart, "{r:?} overlaps {s:?}");
        }
    }
}

#[test]
fn empty_pages_and_links_to_them_are_not_written() {
    let mut canvas = sample();
    let root = canvas.document.pages()[0].id().clone();
    let empty = canvas.document.create_linked_page(&root, 1).unwrap();
    canvas.open.insert(0, empty.clone());
    let json = canvas.to_json();
    assert!(!json.contains(empty.as_str()));
    let loaded = Canvas::from_json(&json).unwrap();
    assert_eq!(loaded.document.pages().len(), 3);
    assert_eq!(loaded.document.links().len(), 3);
}

#[test]
fn log_notes_round_trip_with_their_sessions_and_links() {
    let json = r#"{"nodes":[
        {"id":"l","type":"log","title":"Build","inputFile":"./b.log","x":0,"y":0,"width":1,"height":1,
         "sessions":{"2026-01-01T09:00:00Z":{"name":"first","text":"a\nb"},
                     "2026-01-02T09:00:00Z":{"text":"c"}}},
        {"id":"n","type":"text","title":"Note","text":"x","x":0,"y":0,"width":1,"height":1}],
      "edges":[{"id":"e","fromNode":"n","fromParagraph":0,"toNode":"l","toParagraph":0}]}"#;
    let canvas = Canvas::from_json(json).unwrap();
    let log = canvas.document.page(&NodeId::from("l")).unwrap();
    assert_eq!(log.buffer().line(1), "(2) session:   input file: ./b.log");
    assert_eq!(
        log.paragraphs().collect::<Vec<_>>(),
        ["c"],
        "the newest shown"
    );
    assert_eq!(
        titles(&canvas.document, &NodeId::from("n"), 1),
        [("Build", 3)]
    );
    let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
    let node = &saved["nodes"][0];
    assert_eq!(node["type"], "log");
    assert_eq!(node["inputFile"], "./b.log");
    assert_eq!(node.get("text"), None);
    assert_eq!(
        node["sessions"],
        json!({"2026-01-01T09:00:00Z": {"name": "first", "text": "a\nb"},
               "2026-01-02T09:00:00Z": {"text": "c"}})
    );
    let edge = &saved["edges"][0];
    assert_eq!(
        (edge["fromParagraph"].clone(), edge["toParagraph"].clone()),
        (json!(0), json!(0))
    );
}

#[test]
fn a_log_notes_executable_flag_round_trips() {
    let json = r#"{"nodes":[{"id":"l","type":"log","title":"T","inputFile":"./t.log","x":0,"y":0,"executable":true,"sessions":{}}],"edges":[]}"#;
    let canvas = Canvas::from_json(json).unwrap();
    assert!(canvas
        .document
        .page(&NodeId::from("l"))
        .unwrap()
        .log_executable());
    let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
    assert_eq!(saved["nodes"][0]["executable"], true);
}

#[test]
fn a_log_notes_default_contents_round_trip_beside_its_sessions() {
    let json = r##"{"nodes":[
        {"id":"l","type":"log","title":"Tests","inputFile":"./t.log","x":0,"y":0,
         "defaults":"#!/bin/sh\n{ cargo test; exit; } > \"$0\" 2>&1",
         "sessions":{}}],"edges":[]}"##;
    let canvas = Canvas::from_json(json).unwrap();
    let page = canvas.document.page(&NodeId::from("l")).unwrap();
    assert_eq!(page.log().unwrap().shown.as_deref(), Some(log::DEFAULTS));
    assert_eq!(page.paragraphs().count(), 2, "shown, with no session yet");
    let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
    let node = &saved["nodes"][0];
    assert_eq!(
        node["defaults"],
        "#!/bin/sh\n{ cargo test; exit; } > \"$0\" 2>&1"
    );
    assert_eq!(node["sessions"], json!({}), "not saved as a session");
    assert_eq!(node.get("executable"), None, "left out while false");
    // Without default contents, the field is left out.
    let json = r#"{"nodes":[{"id":"l","type":"log","title":"T","inputFile":"./t.log","x":0,"y":0,"sessions":{}}],"edges":[]}"#;
    let saved: Value = serde_json::from_str(&Canvas::from_json(json).unwrap().to_json()).unwrap();
    assert_eq!(saved["nodes"][0].get("defaults"), None);
}

#[test]
fn file_notes_keep_only_their_title_and_file() {
    let json = r#"{"nodes":[{"id":"f","type":"textfile","title":"Todo","inputFile":"./todo.md",
        "x":0,"y":0,"width":1,"height":1}],"edges":[]}"#;
    let canvas = Canvas::from_json(json).unwrap();
    let page = canvas.document.page(&NodeId::from("f")).unwrap();
    assert_eq!(page.buffer().line(1), "input file: ./todo.md");
    let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
    let node = &saved["nodes"][0];
    assert_eq!(
        (node["type"].clone(), node["inputFile"].clone()),
        (json!("textfile"), json!("./todo.md"))
    );
    assert_eq!((node.get("text"), node.get("sessions")), (None, None));
}

#[test]
fn links_to_a_file_notes_lines_load_and_save() {
    let json = r#"{"nodes":[
        {"id":"f","type":"textfile","title":"Lexer","inputFile":"./lexer.rs","x":0,"y":0},
        {"id":"n","type":"text","title":"Review","text":"this loop","x":500,"y":0}],
      "edges":[
        {"id":"e1","fromNode":"n","fromParagraph":0,"toNode":"f","toLines":[55,40],"label":"here"},
        {"id":"e2","fromNode":"n","toNode":"f","fromLines":[1,2]}]}"#;
    let canvas = Canvas::from_json(json).unwrap();
    // e2's lines are on a note that is not a file note: it links the
    // notes as a whole, beside e1.
    let [link, whole] = canvas.document.links() else {
        panic!("two links")
    };
    let f = NodeId::from("f");
    assert_eq!(whole.lines, [None, None]);
    assert_eq!(link.lines_on(&f), crate::document::Lines::new(40, 55));
    assert_eq!(canvas.document.line_of(&link.ends[1]), Some(0));
    let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
    let edges = saved["edges"].as_array().unwrap();
    let e1 = edges.iter().find(|e| e["id"] == "e1").unwrap();
    assert_eq!(e1["toLines"], json!([40, 55]));
    assert_eq!(
        (e1["fromParagraph"].clone(), e1.get("toParagraph")),
        (json!(0), None)
    );
    // The edge whose lines don't apply is kept as it was.
    let e2 = edges.iter().find(|e| e["id"] == "e2").unwrap();
    assert_eq!(e2["fromLines"], json!([1, 2]));
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("notegraph-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn write_atomic_creates_directories_and_leaves_no_temp_file() {
    let dir = temp_dir("write-atomic");
    let path = dir.join("nested/work.canvas");
    write_atomic(&path, "one").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one");
    write_atomic(&path, "two, longer").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "two, longer");
    let left: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["work.canvas"], "the temp file is renamed away");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn write_atomic_keeps_symlinks_and_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("write-atomic-link");
    std::fs::create_dir_all(dir.join("real")).unwrap();
    let real = dir.join("real/work.canvas");
    let link = dir.join("work.canvas");
    write_atomic(&real, "one").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    write_atomic(&link, "two").unwrap();
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "still a link"
    );
    assert_eq!(std::fs::read_to_string(&real).unwrap(), "two");
    let mode = std::fs::metadata(&real).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "permissions kept");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn save_round_trips_and_layout_document_makes_the_file_arranged() {
    let dir = temp_dir("save-layout");
    let path = dir.join("work.canvas");
    // An unarranged file: no notegraph.grid, so no cells are read.
    let canvas = sample();
    assert!(!crate::grid::arranged(&canvas.document));
    canvas.save(&path).unwrap();
    let mut loaded = Canvas::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(!crate::grid::arranged(&loaded.document));
    // Arranging and saving writes notegraph.grid and the cells, and
    // the saved file reads back arranged.
    crate::grid::layout_document(&mut loaded.document);
    assert!(crate::grid::arranged(&loaded.document));
    loaded.save(&path).unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved["notegraph"]["grid"].is_object(), "grid pitch written");
    let again = Canvas::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(crate::grid::arranged(&again.document));
    assert_eq!(
        crate::grid::cells(&again.document),
        crate::grid::cells(&loaded.document)
    );
    std::fs::remove_dir_all(dir).unwrap();
}
