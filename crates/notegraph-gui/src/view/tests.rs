use super::*;
use crate::graph::{
    label_box, min_zoom, Editing, GraphView, Stage, FULL_ZOOM, GROUP_OVERVIEW_ZOOM, OVERVIEW_ZOOM,
};
use notegraph_core::settings::Wallpaper;
use notegraph_core::stacks::{Stack, Stacks};
use notegraph_core::{EditCommand, Motion};

fn fonts() -> Fonts {
    Fonts::load("", FONT_SIZE).expect("a monospace font must be installed")
}

/// The title's row in [`test_metrics`]: a first-level heading's, half
/// as tall again as the text's 20.
const TITLE_H: f32 = 30.0;

/// A document whose first page is "Root" with `paragraphs`, and a
/// second page, "Child", linked as a whole to the first paragraph.
fn linked_document(paragraphs: &[&str]) -> (Document, NodeId, NodeId) {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    let page = doc.page_mut(&root).unwrap();
    page.insert("Root");
    for p in paragraphs {
        page.apply(EditCommand::Newline, 90);
        page.insert(p);
    }
    page.set_cursor(Cursor { line: 1, col: 0 });
    let child = doc.create_linked_page(&root, 1).unwrap();
    doc.page_mut(&child).unwrap().insert("Child\nbody");
    (doc, root, child)
}

fn scene<'a>(doc: &'a Document, ws: &'a Workspace, m: &'a Metrics, theme: &'a Theme) -> Scene<'a> {
    Scene {
        document: doc,
        theme,
        workspace: ws,
        metrics: m,
        width: 1000.0,
        height: 600.0,
        expanded: None,
        focus: Focus::Pane(Pane::Primary),
        focus_mode: FocusMode::Off,
        highlight: None,
        label_edit: None,
        dim_others: false,
        // 560 canvas units wide in the 1000-pixel window, as tests
        // were written for.
        note_size: (56.0, 80.0),
        panel_help: true,
        // Tests' scenes keep these for the whole run.
        keys: Box::leak(Box::default()),
        run_keys: &[],
        max_visible_sections: 3,
        section_stack: &[],
        stacks: notegraph_core::stacks::Stacks::default(),
        current_file: "test.canvas",
        canvases: &[],
        canvas_slots: &[],
        completion: None,
        current_path: "/test.canvas",
        banner: None,
        link_edges: &[],
        vim: None,
        wallpaper: notegraph_core::settings::Wallpaper::Stipple,
        recolor: None,
        group_background: None,
        pins: &[],
    }
}

fn workspace(doc: &Document, primary: &NodeId) -> Workspace {
    Workspace::new(doc, std::slice::from_ref(primary), &[])
}

/// The child section of [`linked_document`], expanded.
fn expanded(doc: &Document, child: &NodeId) -> Expanded {
    Expanded {
        page: child.clone(),
        link: Some(doc.links()[0].id),
        main_line: 1,
        line: 0,
        pinned: false,
        stack: Stack::Linked,
    }
}

fn render(scene: &Scene, fonts: &mut Fonts, screen: &mut Screen, hover: &Hit) -> Vec<u32> {
    let (w, h) = (scene.width as usize, scene.height as usize);
    let mut pixels = vec![0; w * h];
    screen.draw(
        &mut Canvas::new(&mut pixels, w, h),
        scene,
        fonts,
        true,
        hover,
    );
    pixels
}

/// Whether any pixel of `rect` is `color`.
/// Whether any pixel of `rect`, clipped to the window's width, is
/// `color`. (Unclipped, a rect past the right edge would read the
/// next row's pixels.)
fn any_in(pixels: &[u32], width: f32, rect: Rect, color: Rgb) -> bool {
    let right = rect.right().min(width).max(0.0) as usize;
    (rect.y.max(0.0) as usize..rect.bottom().max(0.0) as usize)
        .any(|y| (rect.x.max(0.0) as usize..right).any(|x| pixels[y * width as usize + x] == color))
}

/// Whether every pixel of `rect` is `color`.
fn only(pixels: &[u32], width: f32, rect: Rect, color: Rgb) -> bool {
    (rect.y as usize..rect.bottom() as usize).all(|y| {
        (rect.x as usize..rect.right() as usize).all(|x| pixels[y * width as usize + x] == color)
    })
}

#[test]
fn a_pinned_note_stays_where_it_is_pinned_on_screen() {
    let (doc, root, child) = linked_document(&["first"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let pins = [notegraph_core::session::Pin {
        note: child.clone(),
        at: (0.1, 0.5),
    }];
    let scene = Scene {
        pins: &pins,
        ..scene(&doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene);
    let at = |view: &GraphView| {
        let nodes = view.nodes(&scene);
        // Drawn last, over the others.
        assert_eq!(nodes.last().unwrap().page, child);
        let rect = nodes.last().unwrap().rect;
        (rect.x, rect.y)
    };
    assert_eq!(at(&view), (100.0, 300.0));
    let main = view.nodes(&scene)[0].rect;
    view.pan(&scene, -30.0, 10.0);
    assert_eq!(at(&view), (100.0, 300.0), "panning leaves it");
    assert_eq!(view.nodes(&scene)[0].rect.x, main.x - 30.0);
    view.zoom_at(&scene, 0.5, (500.0, 300.0));
    assert_eq!(at(&view), (100.0, 300.0), "zooming leaves it");
    // It is hit there, even over another note.
    assert!(matches!(
        view.hit(&scene, 101.0, 301.0, None, None),
        crate::graph::MapHit::Note(page, _) if page == child
    ));
    // Panning keeps the other notes, not the pinned one, in frame.
    view.pan(&scene, 50000.0, 0.0);
    let main = view.nodes(&scene)[0].rect;
    assert!(main.x < 1000.0, "{main:?}");
    assert_eq!(at(&view), (100.0, 300.0));
    // A pin off the window still leaves part of the note in it.
    let far = [notegraph_core::session::Pin {
        note: child.clone(),
        at: (2.0, -1.0),
    }];
    let off = Scene {
        pins: &far,
        ..scene
    };
    let rect = view.nodes(&off).last().unwrap().rect;
    assert!(rect.x < 1000.0 && rect.bottom() > 0.0, "{rect:?}");
}

#[test]
fn the_canvas_view_draws_every_note_where_the_layout_puts_it() {
    let (doc, root, child) = linked_document(&["first"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let nodes = view.nodes(&scene);
    assert_eq!(nodes.len(), 2);
    let (main, linked) = (&nodes[0], &nodes[1]);
    assert_eq!((&main.page, &linked.page), (&root, &child));
    // The linked note to the main one's right, level with it.
    assert!(linked.rect.x > main.rect.right());
    assert_eq!(linked.rect.y, main.rect.y, "level with it");

    view.pan(&scene, -30.0, 10.0);
    let moved = view.nodes(&scene);
    assert_eq!(moved[0].rect.x, main.rect.x - 30.0);
    assert_eq!(moved[0].rect.y, main.rect.y + 10.0);

    let (w, h) = (scene.width as usize, scene.height as usize);
    let mut pixels = vec![0; w * h];
    view.draw(
        &mut Canvas::new(&mut pixels, w, h),
        &mut fonts,
        &scene,
        &Editing::default(),
    );
    let frame = moved[0].rect;
    let edge = Rect { w: 2.0, ..frame };
    // Panning stops with a tenth of a note, across and down, still
    // in the window, and no less than 60 pixels: here the main note
    // at the bottom right corner.
    let shown = |size: f32| (size * 0.1).max(60.0).min(size);
    let mut far = view;
    far.pan(&scene, 5000.0, 5000.0);
    let main = far.nodes(&scene).remove(0).rect;
    assert!((main.x - (1000.0 - shown(main.w))).abs() <= 1.0, "{main:?}");
    assert!((main.y - (600.0 - shown(main.h))).abs() <= 1.0, "{main:?}");
    // And the linked note, rightmost, at the left.
    far.pan(&scene, -10000.0, 0.0);
    let linked = far.nodes(&scene).remove(1).rect;
    assert!(
        (linked.right() - shown(linked.w)).abs() <= 1.0,
        "{linked:?}"
    );
    // Centring on a note brings it back.
    far.centre_on(&scene, &child);
    let linked = far.nodes(&scene).remove(1).rect;
    let centre = linked.x + linked.w / 2.0;
    assert!((centre - 500.0).abs() <= 1.0, "{linked:?}");
    assert!(
        any_in(&pixels, scene.width, edge, theme.info.0),
        "main framed"
    );
    assert!(
        any_in(&pixels, scene.width, frame, theme.text.0),
        "its text"
    );
}

#[test]
fn zooming_only_scales_where_notes_are() {
    let long = "a paragraph long enough to wrap over several rows at full size \
                and then some more words to be sure it wraps";
    let (mut doc, root, _) = linked_document(&[long, "", "second"]);
    // A third note in the main one's column, below a tall note.
    let below = doc.create_linked_page(&root, 3).unwrap();
    doc.page_mut(&below).unwrap().insert("Below\nthird");
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.origin = (0.0, 0.0);
    let places = |view: &GraphView| -> Vec<(f32, f32)> {
        view.nodes(&scene)
            .iter()
            .map(|n| (n.rect.x / view.zoom, n.rect.y / view.zoom))
            .collect()
    };
    let overview = FULL_ZOOM;
    let steady = |view: &mut GraphView, zooms: &[f32]| {
        view.zoom = zooms[0];
        let first = places(view);
        for &zoom in zooms {
            view.zoom = zoom;
            for (a, b) in places(view).iter().zip(&first) {
                // Within the rounding of whole pixels.
                assert!((a.0 - b.0).abs() <= 1.0 / zoom, "{zoom}: {a:?} {b:?}");
                assert!((a.1 - b.1).abs() <= 1.0 / zoom, "{zoom}: {a:?} {b:?}");
            }
        }
    };
    // Down to the overview by full-size heights...
    steady(&mut view, &[1.0, 0.9, 0.7, overview + 0.01]);
    // ...and within it by its slots'.
    let out = min_zoom(&scene);
    steady(
        &mut view,
        &[overview - 0.01, overview * 0.7, out * 1.2, out],
    );
}

/// A root note linked to a child with a long title, and a third note
/// on its own; each with paragraphs.
fn grid_document() -> (Document, NodeId, NodeId, NodeId) {
    let long = "a paragraph long enough to wrap over several rows at full size";
    let (mut doc, root, child) = linked_document(&[long, long]);
    let page = doc.page_mut(&child).unwrap();
    page.set_cursor(Cursor { line: 0, col: 5 });
    page.insert(" with a title far too long to fit a single row of the note");
    let alone = doc.create_page();
    doc.page_mut(&alone).unwrap().insert("Alone\nits text");
    (doc, root, child, alone)
}

#[test]
fn the_overview_is_a_grid_of_notes_alike_showing_their_titles_as_large_as_fit() {
    let (doc, ..) = grid_document();
    let ws = workspace(&doc, doc.pages()[0].id());
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.zoom = OVERVIEW_ZOOM * 0.8;
    let nodes = view.nodes(&scene);
    for node in &nodes {
        let shown: Vec<_> = node
            .text
            .lines
            .iter()
            .filter(|l| l.bottom > l.top)
            .collect();
        assert_eq!(shown.len(), 1, "the title alone");
        assert!(node.text.height <= node.rect.h, "it fits");
        assert_eq!(
            (node.rect.w, node.rect.h),
            (nodes[0].rect.w, nodes[0].rect.h)
        );
    }
    // A long title wraps smaller than a short one.
    let scale = |n: usize| nodes[n].text.lines[0].scale;
    assert!(nodes[1].text.lines[0].rows.len() > 1, "wrapped");
    assert!(scale(2) > scale(1), "{} {}", scale(2), scale(1));
    assert!(scale(2) > heading_size(1).unwrap(), "larger than a heading");
    // Each is centred in the same frame: none starts above its top.
    assert!(nodes.iter().all(|n| n.top >= 0.0));
    // Root and child side by side; the third note rows below the
    // root, where the root's second link would be.
    assert_eq!(nodes[1].rect.y, nodes[0].rect.y);
    assert!(nodes[1].rect.x > nodes[0].rect.right());
    assert_eq!(nodes[2].rect.x, nodes[0].rect.x);
}

#[test]
fn overview_titles_keep_words_whole_and_untitled_log_notes_show_their_hint() {
    let m = test_metrics();
    // At 2.4 times the text, wide enough for the word alone but not
    // with the title's `# `.
    let word = "enhancements";
    let page = Page::from_parts(NodeId::from("a"), word.into(), Vec::new());
    let document = Document::new();
    let columns = 30;
    let text = overview_title_layout(&document, &page, columns, 1000.0, &m);
    assert_eq!(text.lines[0].rows.len(), 1, "never broken mid-word");
    let mut log = Page::new_log(NodeId::from("l"), String::new());
    log.set_log_input("./Cargo.toml".into());
    let stand_in = hint_page(&document, &log).unwrap();
    assert_eq!(stand_in.title(), "log: Cargo.toml");
    assert_eq!(stand_in.buffer().line_count(), 1, "the title alone");
    let text = overview_title_layout(&document, &log, columns, 1000.0, &m);
    assert_eq!(text.lines.len(), 1);
    assert!(text.lines[0].rows.len() > 1, "wrapped like a title");
}

#[test]
fn the_overviews_grid_shows_while_a_note_is_dragged() {
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = Metrics::new(&mut fonts(), 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    // A plain background, so only the grid is drawn in its colors.
    scene.wallpaper = notegraph_core::settings::Wallpaper::Solid(
        notegraph_core::settings::Fill::Named("surface"),
    );
    let mut view = GraphView::new(&scene);
    view.zoom = OVERVIEW_ZOOM * 0.8;
    view.origin = (20.0, 20.0);
    let nodes = view.nodes(&scene);
    let (a, c) = (nodes[0].rect, nodes[1].rect);
    let pitch = c.x - a.x;
    // Dragged two columns right, past the child's, into an empty cell.
    let offset = (2.0 * pitch, 0.0);
    let draw = |moving| {
        let (w, h) = (scene.width as usize, scene.height as usize);
        let mut pixels = vec![0; w * h];
        let editing = Editing {
            note: Some(&root),
            moving,
            ..Editing::default()
        };
        let mut fonts = fonts();
        view.draw(
            &mut Canvas::new(&mut pixels, w, h),
            &mut fonts,
            &scene,
            &editing,
        );
        pixels
    };
    let (still, dragging) = (draw(None), draw(Some(offset)));
    // The target's highlight is one box inverting the pixels under it,
    // drawn under the dragged note (which sits on the target cell).
    // No dashed grid lines are drawn. Neither is drawn when not
    // dragging.
    let inverted = theme.surface.0 ^ 0x00ff_ffff;
    let gap = (pitch - a.w) / 2.0;
    let edge = |col: f32, row: f32| Rect {
        x: a.x + col * pitch,
        y: a.y + row * (nodes[2].rect.y - a.y) + 4.0,
        w: 1.0,
        h: a.h - 8.0,
    };
    let line = |col: f32, row: f32| Rect {
        x: a.x + col * pitch - gap,
        ..edge(col, row)
    };
    // The dragged note sits on the target cell, above the highlight:
    // no inversion inside its frame, but the box's gap ring left of
    // the cell is inverted.
    let target = Rect {
        x: edge(2.0, 0.0).x + 6.0,
        ..edge(2.0, 0.0)
    };
    assert!(!any_in(&dragging, scene.width, target, inverted));
    let ring = Rect {
        x: edge(2.0, 0.0).x - gap + 1.0,
        w: 1.0,
        ..edge(2.0, 0.0)
    };
    assert!(any_in(&dragging, scene.width, ring, inverted));
    assert!(!any_in(&still, scene.width, ring, inverted));
    // An empty cell's bisecting line shows the plain background,
    // inverted nowhere: no grid lines are drawn at all.
    let empty = line(3.0, 1.0);
    assert!(!any_in(&dragging, scene.width, empty, inverted));
    assert!(!any_in(&still, scene.width, empty, inverted));
    // The inverted box extends half a border width past the cells at
    // its right and bottom edges; past that, the plain background.
    let row_pitch = nodes[2].rect.y - a.y;
    let gap_y = (row_pitch - a.h) / 2.0;
    let bw = crate::graph::frame_width(&m).max(1.0) as i32;
    let right = line(3.0, 0.0);
    assert!(
        any_in(&dragging, scene.width, right, inverted),
        "inner half covered"
    );
    let right_outer = Rect {
        x: right.x + bw as f32 - 1.0,
        ..right
    };
    assert!(
        !any_in(&dragging, scene.width, right_outer, inverted),
        "outer half plain"
    );
    let bottom = Rect {
        x: a.x + 2.0 * pitch,
        y: a.y + row_pitch - gap_y,
        w: a.w,
        h: 1.0,
    };
    assert!(
        any_in(&dragging, scene.width, bottom, inverted),
        "inner half covered"
    );
    let bottom_outer = Rect {
        y: bottom.y + bw as f32 - 1.0,
        ..bottom
    };
    assert!(
        !any_in(&dragging, scene.width, bottom_outer, inverted),
        "outer half plain"
    );
}

#[test]
fn a_note_dropped_above_the_grid_moves_the_others_down_in_its_place() {
    use notegraph_core::grid::{self, Cell};
    let (mut doc, root, child, alone) = grid_document();
    let (m, theme) = (test_metrics(), Theme::default());
    let ws = workspace(&doc, &root);
    let (mut view, before, cell) = {
        let scene = scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        view.zoom = OVERVIEW_ZOOM * 0.8;
        let nodes = view.nodes(&scene);
        let (a, below) = (nodes[0].rect, nodes[2].rect);
        // The note on its own, dragged a row above the root.
        let up = (0.0, a.y - (below.y - a.y) - below.y);
        let cell = view.drop_cell(&scene, &alone, up);
        let before: Vec<_> = nodes.iter().map(|n| (n.page.clone(), n.rect)).collect();
        (view, before, cell)
    };
    assert_eq!(cell, Some(Cell { col: 0, row: -1 }));
    let shift = grid::move_note(&mut doc, &alone, cell.unwrap()).unwrap();
    assert_eq!(shift, Cell { col: 0, row: 1 }, "the grid starts at 0 again");
    let cells = grid::cells(&doc);
    assert_eq!(cells[&alone], Cell { col: 0, row: 0 });
    assert_eq!(cells[&root], Cell { col: 0, row: 1 });
    let scene = scene(&doc, &ws, &m, &theme);
    view.follow_shift(&scene, shift);
    let after = view.nodes(&scene);
    let at = |id: &NodeId| after.iter().find(|n| n.page == *id).unwrap().rect;
    // The others stay where they were on screen; the moved note sits
    // a row above the root.
    for (id, rect) in before.iter().filter(|(id, _)| *id != alone) {
        assert!((at(id).y - rect.y).abs() <= 1.0, "{id}");
        assert!((at(id).x - rect.x).abs() <= 1.0, "{id}");
    }
    assert!(at(&alone).bottom() < at(&root).y);
    let _ = child;
}

#[test]
fn a_note_dropped_on_another_in_the_overview_swaps_with_it() {
    use notegraph_core::grid::{self, Cell};
    let (mut doc, root, child, alone) = grid_document();
    let (m, theme) = (test_metrics(), Theme::default());
    let ws = workspace(&doc, &root);
    let (overview, cell) = {
        let scene = scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        view.zoom = OVERVIEW_ZOOM * 0.8;
        let nodes = view.nodes(&scene);
        let (a, c) = (nodes[0].rect, nodes[1].rect);
        // Not in the overview, nothing is dropped.
        let mut closer = view.clone();
        closer.zoom = 0.9;
        assert_eq!(closer.drop_cell(&scene, &alone, (0.0, 0.0)), None);
        // Dragged most of the way onto the child.
        let near = ((c.x - a.x) * 0.8, (c.y - a.y) + 3.0);
        let cell = view.drop_cell(&scene, &root, near);
        assert_eq!(
            view.drop_cell(&scene, &root, (2.0, -2.0)),
            Some(Cell { col: 0, row: 0 })
        );
        (view, cell)
    };
    assert_eq!(cell, Some(Cell { col: 1, row: 0 }));
    assert!(grid::move_note(&mut doc, &root, cell.unwrap()).is_some());
    let scene = scene(&doc, &ws, &m, &theme);
    let nodes = overview.nodes(&scene);
    let at = |id: &NodeId| nodes.iter().find(|n| n.page == *id).unwrap().rect;
    let (root_at, child_at) = (at(&root), at(&child));
    assert!(root_at.x > child_at.x && root_at.y == child_at.y, "swapped");

    // The arrangement holds at every zoom.
    let mut full = overview;
    full.zoom = 1.0;
    let nodes = full.nodes(&scene);
    let at = |id: &NodeId| nodes.iter().find(|n| n.page == *id).unwrap().rect;
    assert!(at(&root).x > at(&child).x && at(&root).y == at(&child).y);
    assert!(
        at(&alone).y >= at(&root).bottom().max(at(&child).bottom()),
        "rows clear"
    );
}

#[test]
fn zoomed_out_notes_never_reach_the_note_below() {
    let long = "a paragraph long enough to wrap over several rows at full size \
                and then some more words to be sure it wraps";
    let (mut doc, root, _) = linked_document(&[long, long, long, "second"]);
    let below = doc.create_linked_page(&root, 3).unwrap();
    doc.page_mut(&below).unwrap().insert("Below\nthird");
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let mut zoom = 1.0;
    while zoom > min_zoom(&scene) {
        view.zoom = zoom;
        let nodes = view.nodes(&scene);
        for a in &nodes {
            for b in nodes.iter().filter(|b| b.page != a.page) {
                let overlap = a.rect.intersect(&b.rect);
                assert!(overlap.is_empty(), "{zoom}");
            }
        }
        zoom *= 0.9;
    }
}

#[test]
fn zooming_out_shrinks_whole_notes_then_changes_size_once_for_the_overview() {
    let long = "a paragraph long enough to wrap over several rows at full size \
                and then some more words to be sure it wraps";
    let (doc, root, _) = linked_document(&[long, "", "second"]);
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let full = view.nodes(&scene);
    assert!(full[0].text.lines[1].rows.len() > 1, "wrapped at full size");

    // Down to the overview the notes shrink with the canvas, all their
    // text wrapped as at full size.
    for zoom in [0.75, FULL_ZOOM] {
        view.zoom = zoom;
        assert_eq!(view.stage(), Stage::Full);
        assert!(!view.reflowed());
        // Text scale rounds to whole half-pixels of the font size.
        assert!(
            (view.text_scale(&scene) - zoom).abs() <= 0.5 / m.font_px(),
            "{zoom}"
        );
        let shrunk = view.nodes(&scene);
        let h = shrunk[0].rect.h / view.text_scale(&scene);
        assert!((h - full[0].rect.h).abs() <= 2.0 / zoom, "{zoom}");
        for (a, b) in shrunk[0].text.lines.iter().zip(&full[0].text.lines) {
            assert_eq!(a.rows, b.rows, "no reflow at {zoom}");
        }
    }

    // Then the one change of size: the overview, its text larger.
    view.zoom = FULL_ZOOM - 0.001;
    assert_eq!(view.stage(), Stage::Overview);
    assert!(view.text_scale(&scene) > OVERVIEW_ZOOM);
    let overview = view.nodes(&scene);
    let text = &overview[0].text;
    assert!(!text.lines[0].rows.is_empty(), "the title");
    assert!(text.lines[1..].iter().all(|l| l.bottom == l.top), "alone");
    let words = text.lines[0].rows.clone();

    // Further out, into the group and then the canvas overview,
    // capped at half the canvas overview's threshold: there most
    // notes' text is hidden, so the 4px floor does not bind.
    view.zoom = crate::graph::CANVAS_OVERVIEW_ZOOM * 0.8;
    assert_eq!(view.stage(), Stage::CanvasOverview);
    assert!(
        view.zoom >= min_zoom(&scene),
        "the canvas overview is reachable"
    );
    view.zoom_at(&scene, 0.01, (0.0, 0.0));
    assert_eq!(view.zoom, min_zoom(&scene), "capped");
    assert_eq!(view.stage(), Stage::CanvasOverview);
    let tiny = view.nodes(&scene);
    assert!(tiny[0].rect.w < overview[0].rect.w);
    assert_eq!(tiny[0].text.lines[0].rows, words, "same title");
    // Then into the canvas overview, capped at half its threshold:
    // there only file names and plain note boxes are drawn, so the
    // 4px floor does not bind.
    view.zoom_at(&scene, 0.01, (0.0, 0.0));
    assert_eq!(view.zoom, min_zoom(&scene), "capped");
    assert_eq!(view.stage(), Stage::CanvasOverview);
    // Zooming back in stops at full size.
    view.zoom_at(&scene, 1000.0, (0.0, 0.0));
    assert_eq!(view.zoom, 1.0);
}

#[test]
fn links_are_drawn_as_curves_with_their_labels() {
    let (mut doc, root, child) = linked_document(&["first"]);
    let link = doc.links()[0].id;
    doc.set_label(link, "because");
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let view = GraphView::new(&scene);
    let nodes = view.nodes(&scene);
    let edges = view.edges(&scene, &nodes, None);
    assert_eq!(edges.len(), 1);
    let edge = &edges[0];
    let (main, linked) = (&nodes[0], &nodes[1]);
    assert_eq!(nodes[1].page, child);
    let row = |n: &crate::graph::Node, line: usize| {
        let shown = &n.text.lines[line];
        let half = shown.metrics(&m).line_height() / 2.0;
        let y = n.rect.y + m.px(12.0) + shown.top + half;
        y.floor() + 0.5
    };
    // From the main note's first paragraph on its right to the linked
    // note's title on its left.
    assert_eq!(edge.points[0], (main.rect.right() + 0.5, row(main, 1)));
    assert_eq!(edge.points[3], (linked.rect.x - 0.5, row(linked, 0)));
    assert!(edge.primary);
    assert_eq!(edge.label, "because");

    let (w, h) = (scene.width as usize, scene.height as usize);
    let mut pixels = vec![0; w * h];
    view.draw(
        &mut Canvas::new(&mut pixels, w, h),
        &mut fonts,
        &scene,
        &Editing::default(),
    );
    let gap = Rect {
        x: main.rect.right() + 1.0,
        y: main.rect.y,
        w: linked.rect.x - main.rect.right() - 2.0,
        h: main.rect.h,
    };
    assert!(any_in(&pixels, scene.width, gap, theme.info.0), "curve");
    let label = label_box(edge, &nodes, &m).rect;
    assert!(any_in(&pixels, scene.width, label, theme.info.0), "label");
}

#[test]
fn long_labels_wrap_between_their_notes_and_keep_clear_of_every_note() {
    let (mut doc, root, _) = linked_document(&["first", "second"]);
    let link = doc.links()[0].id;
    let long = "because this one explains at some length why these two notes belong together";
    doc.set_label(link, long);
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let view = GraphView::new(&scene);
    let nodes = view.nodes(&scene);
    let edges = view.edges(&scene, &nodes, None);
    let label = label_box(&edges[0], &nodes, &m);
    assert!(label.rows.len() > 1, "wrapped");
    let text: String = label
        .rows
        .iter()
        .map(|r| long.chars().skip(r.start).take(r.len()).collect::<String>())
        .collect();
    assert_eq!(text, long, "every word, once");
    let clear = m.px(16.0);
    let r = label.rect;
    assert!(r.x >= nodes[0].rect.right() + clear, "{r:?}");
    assert!(r.right() <= nodes[1].rect.x - clear, "{r:?}");
    for n in &nodes {
        let around = Rect {
            x: r.x - clear + 1.0,
            y: r.y - clear + 1.0,
            w: r.w + 2.0 * clear - 2.0,
            h: r.h + 2.0 * clear - 2.0,
        };
        let o = n.rect.intersect(&around);
        assert!(o.is_empty(), "clear of {:?}", n.rect);
    }
}

#[test]
fn zoomed_out_notes_are_not_striped() {
    let (doc, root, _) = linked_document(&["first", "second", "third"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    // Whether paragraphs 1 and 2 of the main note have a stripe.
    let draw = |view: &GraphView, fonts: &mut Fonts| {
        let (w, h) = (scene.width as usize, scene.height as usize);
        let mut pixels = vec![0; w * h];
        view.draw(
            &mut Canvas::new(&mut pixels, w, h),
            fonts,
            &scene,
            &Editing::default(),
        );
        let main = view.nodes(&scene).remove(0);
        let pad = view.text_metrics(&scene).px(12.0);
        let striped = |line: usize| {
            let l = &main.text.lines[line];
            let row = Rect {
                x: main.rect.x + 2.0,
                y: main.rect.y + pad + l.top,
                w: main.rect.w - 4.0,
                h: l.bottom - l.top,
            };
            any_in(&pixels, scene.width, row, theme.selection.0)
        };
        (striped(1), striped(2))
    };
    assert_eq!(draw(&view, &mut fonts), (false, false), "full size");
    view.zoom_at(&scene, 0.7, (0.0, 0.0));
    assert_eq!(draw(&view, &mut fonts), (false, false), "text shrinks");
    view.zoom_at(&scene, 0.8, (0.0, 0.0));
    assert_eq!(draw(&view, &mut fonts), (false, false), "reflowed");
}

#[test]
fn linked_paragraphs_are_marked_in_info_in_the_map() {
    let (doc, root, child) = linked_document(&["first", "second"]);
    // The child is the main note, so the root's frame is plain.
    let ws = workspace(&doc, &child);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    // The root's right side in the window, left of the child's.
    view.origin.0 += 100.0;
    let (w, h) = (scene.width as usize, scene.height as usize);
    let mut pixels = vec![0; w * h];
    view.draw(
        &mut Canvas::new(&mut pixels, w, h),
        &mut fonts,
        &scene,
        &Editing::default(),
    );
    let node = view.nodes(&scene).into_iter().find(|n| n.page == root);
    let node = node.unwrap();
    let pad = m.px(12.0);
    let middle = |line: usize| {
        let l = &node.text.lines[line];
        node.rect.y + pad + (l.top + l.bottom) / 2.0
    };
    // Its right side: the left is out of the window.
    // Tall enough to hold a dash wherever the pattern starts.
    let frame_at = |y: f32| Rect {
        x: node.rect.right() - 1.0,
        y,
        w: 1.0,
        h: 2.0 * DASH,
    };
    // Paragraph 1 holds the link; the last is plain.
    let last = node.text.lines.len() - 1;
    assert!(any_in(
        &pixels,
        scene.width,
        frame_at(middle(1)),
        theme.info.0
    ));
    assert!(!any_in(
        &pixels,
        scene.width,
        frame_at(middle(last)),
        theme.info.0
    ));
    let one = &node.text.lines[1];
    let above = Rect {
        x: node.rect.right() - 40.0,
        y: node.rect.y + pad + node.text.lines[0].bottom,
        w: 38.0,
        h: one.top - node.text.lines[0].bottom,
    };
    assert!(
        any_in(&pixels, scene.width, above, theme.info.0),
        "dots above"
    );
}

#[test]
fn revealing_a_note_pans_the_least_to_bring_it_into_view() {
    let (doc, root, child) = linked_document(&["first", "second"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.centre_on(&scene, &root);
    let rect = |view: &GraphView, id: &NodeId| {
        view.nodes(&scene)
            .into_iter()
            .find(|n| n.page == *id)
            .unwrap()
            .rect
    };
    // Far off to the left: revealed just inside the left edge.
    view.pan(&scene, -5000.0, 0.0);
    view.reveal(&scene, &child);
    let r = rect(&view, &child);
    assert!(r.x >= 0.0 && r.right() <= scene.width, "{r:?}");
    // Already in view: nothing moves.
    let before = view.origin;
    view.reveal(&scene, &child);
    assert_eq!(view.origin, before);
}

#[test]
fn aligning_centres_a_paragraph_on_the_pointer() {
    let (doc, root, child) = linked_document(&["first", "second"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.align(&scene, &child, 1, (300.0, 200.0));
    let node = view.nodes(&scene).into_iter().find(|n| n.page == child);
    let node = node.unwrap();
    let body = &node.text.lines[1];
    let x = node.rect.x + node.rect.w / 2.0;
    let y = node.rect.y + m.px(12.0) + (body.top + body.bottom) / 2.0;
    assert!(
        (x - 300.0).abs() <= 1.0 && (y - 200.0).abs() <= 1.0,
        "{x} {y}"
    );
    assert_eq!(view.note_at(&scene, 300.0, 200.0), Some(child.clone()));
}

#[test]
fn notes_keep_all_their_rows_until_the_overview() {
    let long = "word ".repeat(200);
    let (doc, root, _) = linked_document(&[long.as_str()]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let rows = |view: &GraphView| view.nodes(&scene)[0].text.lines[1].rows.len();
    let full = rows(&view);
    assert!(full > 6);
    while view.stage() == Stage::Full {
        assert_eq!(rows(&view), full, "{}", view.zoom);
        view.zoom_at(&scene, 0.95, (0.0, 0.0));
    }
    // The overview shows only the title.
    let paragraph = &view.nodes(&scene)[0].text.lines[1];
    assert_eq!(paragraph.bottom, paragraph.top, "hidden");
}

#[test]
fn clicks_in_the_map_land_in_notes_and_labels_until_the_overview() {
    use crate::graph::MapHit;
    let (mut doc, root, child) = linked_document(&["first"]);
    let link = doc.links()[0].id;
    doc.set_label(link, "because");
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let nodes = view.nodes(&scene);
    let edges = view.edges(&scene, &nodes, None);
    let label = label_box(&edges[0], &nodes, &m).rect;
    let (x, y) = (label.x + 2.0, label.y + label.h / 2.0);
    assert_eq!(
        view.hit(&scene, x, y, None, None),
        MapHit::Label(LinkRef::Doc(link), 0)
    );
    let (x, y) = (label.right() - 2.0, label.y + label.h / 2.0);
    assert_eq!(
        view.hit(&scene, x, y, None, None),
        MapHit::Label(LinkRef::Doc(link), 7)
    );
    let linked = nodes[1].rect;
    let at_title = view.hit(&scene, linked.x + 14.0, linked.y + 14.0, None, None);
    assert_eq!(at_title, MapHit::Note(child, Cursor { line: 0, col: 0 }));
    assert_eq!(view.hit(&scene, 1.0, 1.0, None, None), MapHit::Nothing);

    view.zoom = FULL_ZOOM - 0.01;
    let middle = view.nodes(&scene)[0].rect;
    let (x, y) = (middle.x + 20.0, middle.y + 20.0);
    assert_eq!(
        view.hit(&scene, x, y, None, None),
        MapHit::Nothing,
        "overview"
    );
}

#[test]
fn zooming_into_the_overview_and_back_returns_to_the_same_place() {
    let long = "a paragraph long enough to wrap over several rows at full size";
    let (mut doc, root, child) = linked_document(&[long, long, "third"]);
    let below = doc.create_linked_page(&root, 3).unwrap();
    doc.page_mut(&below).unwrap().insert("Below\nthird");
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let start = view.origin;
    let rect = |view: &GraphView| {
        let nodes = view.nodes(&scene);
        nodes.into_iter().find(|n| n.page == child).unwrap().rect
    };
    let r = rect(&view);
    let at = (r.x + r.w * 0.3, r.y + r.h * 0.6);
    let share = |view: &GraphView| {
        let r = rect(view);
        ((at.0 - r.x) / r.w, (at.1 - r.y) / r.h)
    };
    let mut steps = 0;
    while view.stage() == Stage::Full {
        view.zoom_at(&scene, 0.8, at);
        steps += 1;
    }
    // Across into the overview the note stays under the pointer...
    let (fx, fy) = share(&view);
    assert!(
        (fx - 0.3).abs() < 0.05 && (fy - 0.6).abs() < 0.05,
        "{fx} {fy}"
    );
    for _ in 0..steps {
        view.zoom_at(&scene, 1.25, at);
    }
    // ...and back at full size the view is where it started.
    assert_eq!(view.zoom, 1.0);
    assert!(
        (view.origin.0 - start.0).abs() <= 2.0,
        "{:?} {start:?}",
        view.origin
    );
    assert!(
        (view.origin.1 - start.1).abs() <= 2.0,
        "{:?} {start:?}",
        view.origin
    );
}

#[test]
fn the_note_typed_into_in_the_map_dims_its_other_paragraphs() {
    let (doc, root, _) = linked_document(&["first", "second"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    let view = GraphView::new(&scene);
    let (w, h) = (scene.width as usize, scene.height as usize);
    let editing = Editing {
        note: Some(&root),
        typing: true,
        ..Editing::default()
    };
    // The cursor is in the first paragraph: the title is dimmed.
    let node = &view.nodes(&scene)[0];
    let title = &node.text.lines[0];
    let top = node.text_top(&view.text_metrics(&scene));
    let row = Rect {
        y: top + title.top,
        h: title.bottom - title.top,
        ..node.rect
    };
    let mut title_text = |dim: bool| {
        scene.dim_others = dim;
        let mut pixels = vec![0; w * h];
        view.draw(
            &mut Canvas::new(&mut pixels, w, h),
            &mut fonts,
            &scene,
            &editing,
        );
        any_in(&pixels, scene.width, row, theme.text.0)
    };
    assert!(title_text(false));
    assert!(!title_text(true), "dimmed");
}

#[test]
fn tall_notes_on_the_map_scroll_within_most_of_the_window() {
    let lines: Vec<String> = (0..60).map(|i| format!("line {i}")).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (mut doc, root, child) = linked_document(&refs);
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let mut view = GraphView::new(&scene(&doc, &ws, &m, &theme));
    let node = |doc: &Document, view: &GraphView, id: &NodeId| {
        let scene = scene(doc, &ws, &m, &theme);
        view.nodes(&scene)
            .into_iter()
            .find(|n| &n.page == id)
            .unwrap()
    };
    // At most 80% of the window tall; the rest scrolls.
    let tall = node(&doc, &view, &root);
    let height = scene(&doc, &ws, &m, &theme).height;
    assert!(tall.rect.h <= 0.8 * height, "{}", tall.rect.h);
    assert!(tall.range > 0.0);
    assert_eq!(tall.top, 0.0);
    assert_eq!(node(&doc, &view, &child).range, 0.0, "short notes whole");
    {
        let scene = scene(&doc, &ws, &m, &theme);
        assert!(view.scroll_note(&scene, &root, 100.0));
        assert!(
            !view.scroll_note(&scene, &child, 100.0),
            "nothing to scroll"
        );
    }
    assert_eq!(node(&doc, &view, &root).top, -100.0);
    {
        let scene = scene(&doc, &ws, &m, &theme);
        view.scroll_note(&scene, &root, 1e6);
    }
    let end = node(&doc, &view, &root);
    assert_eq!(-end.top, end.range, "no further than its end");

    // Typing scrolls the note, not the canvas, to keep the cursor in it.
    let origin = view.origin;
    let page = doc.page_mut(&root).unwrap();
    page.set_cursor(Cursor { line: 2, col: 0 });
    view.follow_cursor(&scene(&doc, &ws, &m, &theme), &root);
    assert_eq!(view.origin, origin, "no panning");
    let n = node(&doc, &view, &root);
    let tm = view.text_metrics(&scene(&doc, &ws, &m, &theme));
    let cursor = doc.page(&root).unwrap().cursor();
    let y = n.text_top(&tm) + n.text.cursor_position(cursor, &tm).0;
    assert!(y >= n.rect.y && y + m.line_height <= n.rect.bottom(), "{y}");

    // In the overview notes do not scroll.
    let mut overview = view.clone();
    overview.zoom = OVERVIEW_ZOOM * 0.8;
    let scene = scene(&doc, &ws, &m, &theme);
    assert!(!overview.scroll_note(&scene, &root, 10.0));
}

#[test]
fn map_notes_are_as_wide_and_at_most_as_tall_as_their_settings_say() {
    let lines: Vec<String> = (0..60).map(|i| format!("line {i}")).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (doc, root, _) = linked_document(&refs);
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    let rect = |scene: &Scene| {
        let view = GraphView::new(scene);
        let nodes = view.nodes(scene);
        nodes.into_iter().find(|n| n.page == root).unwrap().rect
    };
    for (width, height) in [(56.0, 80.0), (30.0, 50.0)] {
        scene.note_size = (width, height);
        let r = rect(&scene);
        let w = scene.width * width / 100.0;
        assert!((r.w - w).abs() <= 2.0, "{} {w}", r.w);
        assert!(r.h <= scene.height * height / 100.0, "{}", r.h);
        assert!(
            r.h >= scene.height * height / 100.0 - m.line_height,
            "{}",
            r.h
        );
    }
}

#[test]
fn a_map_view_kept_in_the_file_comes_back_where_it_was() {
    let lines: Vec<String> = (0..60).map(|i| format!("line {i}")).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (doc, root, child) = linked_document(&refs);
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.zoom_at(&scene, 0.8, (300.0, 200.0));
    view.pan(&scene, -40.0, 25.0);
    view.scroll_note(&scene, &root, 120.0);
    let kept = view.session(&scene, Some(child.clone()));
    assert_eq!(kept.note, Some(child));
    let back = GraphView::restored(&scene, &kept);
    assert_eq!(back.zoom, view.zoom);
    assert!(
        (back.origin.0 - view.origin.0).abs() <= 1.0,
        "{:?}",
        back.origin
    );
    assert!(
        (back.origin.1 - view.origin.1).abs() <= 1.0,
        "{:?}",
        back.origin
    );
    assert_eq!(back.scroll, view.scroll);
    // In a window of another size, the same point is at its centre.
    let wide = Scene {
        width: 1600.0,
        ..scene
    };
    let moved = GraphView::restored(&wide, &kept);
    let again = moved.session(&wide, None);
    assert!((again.centre.0 - kept.centre.0).abs() < 1.0);
    assert!((again.centre.1 - kept.centre.1).abs() < 1.0);
}

#[test]
fn a_tall_notes_scrollbar_shows_only_while_it_is_selected() {
    let lines: Vec<String> = (0..60).map(|i| format!("line {i}")).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (doc, root, child) = linked_document(&refs);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    scene.wallpaper = notegraph_core::settings::Wallpaper::Solid(
        notegraph_core::settings::Fill::Named("background"),
    );
    let mut view = GraphView::new(&scene);
    // Scrolled to its end, the thumb is at the bottom, clear of links.
    view.scroll_note(&scene, &root, 1e6);
    assert!(
        view.note_scrollbar(&scene, &child).is_none(),
        "short notes have none"
    );
    let bar = view.note_scrollbar(&scene, &root).unwrap();
    let node = view
        .nodes(&scene)
        .into_iter()
        .find(|n| n.page == root)
        .unwrap();
    // The thumb touches the note's right edge, at least 12 wide, and
    // travels the empty strip beside it.
    assert_eq!(bar.thumb.x, node.rect.right());
    assert!(bar.thumb.w >= 12.0, "{}", bar.thumb.w);
    assert_eq!((bar.track.y, bar.track.h), (node.rect.y, node.rect.h));
    assert_eq!(bar.thumb.bottom(), bar.track.bottom());
    let (w, h) = (scene.width as usize, scene.height as usize);
    let mut draw = |view: &GraphView, note: Option<&NodeId>| {
        let mut pixels = vec![0; w * h];
        let editing = Editing {
            note,
            ..Editing::default()
        };
        view.draw(
            &mut Canvas::new(&mut pixels, w, h),
            &mut fonts,
            &scene,
            &editing,
        );
        pixels
    };
    let bw = crate::graph::frame_width(&m);
    let thumb = Rect {
        x: bar.thumb.x + 2.0 * bw,
        y: bar.thumb.y + 2.0 * bw,
        w: 2.0,
        h: bar.thumb.h - 4.0 * bw,
    };
    let above = Rect {
        y: bar.track.y + 4.0,
        h: 4.0,
        ..thumb
    };
    // Where the note's edge meets the thumb: inside the one shape.
    let seam = Rect {
        x: node.rect.right() - bw,
        w: bw,
        ..thumb
    };
    // The note's frame color: `border`, as it has none of its own.
    let hidden = draw(&view, None);
    assert!(
        !any_in(&hidden, scene.width, thumb, theme.border.0),
        "hidden"
    );
    let shown = draw(&view, Some(&root));
    assert!(any_in(&shown, scene.width, thumb, theme.border.0), "thumb");
    assert!(
        !any_in(&shown, scene.width, above, theme.border.0),
        "no tray above it"
    );
    assert!(
        !any_in(&shown, scene.width, seam, theme.selection.0),
        "no border between the note and the thumb"
    );
    let outside = Rect {
        x: bar.thumb.right() - bw,
        w: bw,
        ..bar.thumb
    };
    assert!(
        !any_in(&shown, scene.width, outside, theme.selection.0),
        "the cursor's paragraph is not beside the thumb"
    );
    // Back at the top the thumb is beside the cursor's paragraph, the
    // first: the dashes beside it are on the thumb's side.
    view.scroll_note(&scene, &root, -1e6);
    let bar = view.note_scrollbar(&scene, &root).unwrap();
    let shown = draw(&view, Some(&root));
    let outside = Rect {
        x: bar.thumb.right() - bw,
        w: bw,
        ..bar.thumb
    };
    assert!(
        any_in(&shown, scene.width, outside, theme.selection.0),
        "dashed beside the cursor's paragraph"
    );
}

#[test]
fn links_beside_a_map_notes_thumb_leave_from_its_side() {
    let lines: Vec<String> = (0..60).map(|i| format!("line {i}")).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (doc, root, _) = linked_document(&refs);
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let view = GraphView::new(&scene);
    let nodes = view.nodes(&scene);
    let note = nodes.iter().find(|n| n.page == root).unwrap();
    let bar = view.note_scrollbar(&scene, &root).unwrap();
    // At the top, the thumb is beside the first paragraph's link.
    let start = |selected| view.edges(&scene, &nodes, selected)[0].points[0];
    let (x, y) = start(Some(&root));
    assert!(y >= bar.thumb.y && y < bar.thumb.bottom());
    assert_eq!(x, bar.thumb.right() + 0.5, "round the thumb");
    assert_eq!(start(None).0, note.rect.right() + 0.5, "unselected");
}

#[test]
fn typing_near_the_windows_edge_on_the_map_pans_it() {
    let (mut doc, root, _) = linked_document(&["a fairly long first paragraph"]);
    doc.page_mut(&root)
        .unwrap()
        .set_cursor(Cursor { line: 1, col: 20 });
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let note = |view: &GraphView| {
        let nodes = view.nodes(&scene);
        nodes.into_iter().find(|n| n.page == root).unwrap().rect
    };
    // Pushed down and right until its text runs off the window.
    let r = note(&view);
    view.origin.0 += scene.width - r.x - 40.0;
    view.origin.1 += scene.height - r.y - 20.0;
    view.follow_cursor(&scene, &root);
    let r = note(&view);
    assert!(
        r.y + 2.0 * m.line_height() < scene.height - 40.0,
        "panned up"
    );
    assert!(r.x + 20.0 * m.advance() < scene.width - 40.0, "panned left");
    // Typing in sight does not pan.
    let before = view.origin;
    view.follow_cursor(&scene, &root);
    assert_eq!(view.origin, before);
}

#[test]
fn the_cursors_paragraph_is_marked_solid_when_one_row_else_dashed() {
    let long = "word ".repeat(60);
    let (mut doc, root, _) = linked_document(&["short", long.trim()]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let bw = crate::graph::frame_width(&m);
    let mut side = |doc: &Document, line: usize| {
        let ws = workspace(doc, &root);
        let scene = scene(doc, &ws, &m, &theme);
        let view = GraphView::new(&scene);
        let node = view
            .nodes(&scene)
            .into_iter()
            .find(|n| n.page == root)
            .unwrap();
        let tm = view.text_metrics(&scene);
        let text = &node.text.lines[line];
        let (w, h) = (scene.width as usize, scene.height as usize);
        let mut pixels = vec![0; w * h];
        let editing = Editing {
            note: Some(&root),
            ..Editing::default()
        };
        view.draw(
            &mut Canvas::new(&mut pixels, w, h),
            &mut fonts,
            &scene,
            &editing,
        );
        let x = node.rect.x as usize;
        let top = node.text_top(&tm) + text.top;
        let bottom = node.text_top(&tm) + text.bottom;
        (top as usize + 2..bottom as usize - 2)
            .map(|y| pixels[y * w + x + (bw as usize) / 2])
            .collect::<Vec<_>>()
    };
    drop(ws);
    doc.page_mut(&root)
        .unwrap()
        .set_cursor(Cursor { line: 1, col: 0 });
    let one = side(&doc, 1);
    assert!(one.iter().all(|&p| p == theme.selection.0), "solid");
    doc.page_mut(&root)
        .unwrap()
        .set_cursor(Cursor { line: 2, col: 0 });
    let wrapped = side(&doc, 2);
    assert!(wrapped.contains(&theme.selection.0), "marked");
    assert!(wrapped.iter().any(|&p| p != theme.selection.0), "dashed");
}

#[test]
fn short_map_notes_never_scroll_at_any_zoom() {
    let (doc, root, child) = linked_document(&["one", "two", "three"]);
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    for _ in 0..40 {
        view.zoom_at(&scene, 0.985, (500.0, 300.0));
        if view.reflowed() {
            break;
        }
        for note in [&root, &child] {
            assert!(
                view.note_scrollbar(&scene, note).is_none(),
                "at zoom {}",
                view.zoom
            );
        }
    }
}

#[test]
fn the_group_overview_draws_notes_as_solid_boxes_and_links_without_labels() {
    let (mut doc, root, child) = linked_document(&["first"]);
    doc.page_mut(&child).unwrap().set_color(Some("2".into()));
    let link = doc.links()[0].id;
    doc.set_label(link, "because");
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    // A plain background: the stipple's dots could pass for a label.
    let scene = Scene {
        wallpaper: notegraph_core::settings::Wallpaper::Solid(
            notegraph_core::settings::Fill::Named("surface"),
        ),
        ..scene(&doc, &ws, &m, &theme)
    };
    let draw = |zoom: f32, fonts: &mut Fonts| {
        let mut view = GraphView::new(&scene);
        view.zoom = zoom;
        view.centre_on(&scene, &root);
        let (w, h) = (scene.width as usize, scene.height as usize);
        let mut pixels = vec![0; w * h];
        let mut canvas = Canvas::new(&mut pixels, w, h);
        view.draw(&mut canvas, fonts, &scene, &Editing::default());
        let note = view
            .nodes(&scene)
            .into_iter()
            .find(|n| n.page == child)
            .unwrap();
        let edges = view.edges(&scene, &view.nodes(&scene), None);
        (pixels, note.rect, edges)
    };
    let (pixels, rect, edges) = draw(GROUP_OVERVIEW_ZOOM * 0.8, &mut fonts);
    let inside = Rect {
        x: rect.x + 4.0,
        y: rect.y + 4.0,
        w: rect.w - 8.0,
        h: rect.h - 8.0,
    };
    let w = scene.width as usize;
    let solid = (inside.y as usize..inside.bottom() as usize).all(|y| {
        (inside.x as usize..inside.right() as usize).all(|x| pixels[y * w + x] == theme.canvas[1].0)
    });
    assert!(solid, "the note is a solid box of its color");
    assert_eq!(edges.len(), 1, "the link is still drawn");
    let middle = edges[0].at(0.5);
    let around = Rect {
        x: middle.0 - 3.0,
        y: middle.1 - 3.0,
        w: 6.0,
        h: 6.0,
    };
    assert!(
        !any_in(&pixels, scene.width, around, theme.background.0),
        "no label box over the link's middle"
    );
    let (pixels, rect, _) = draw(OVERVIEW_ZOOM * 0.8, &mut fonts);
    let inner = Rect {
        x: rect.x + 8.0,
        y: rect.y + 8.0,
        w: rect.w - 16.0,
        h: rect.h - 16.0,
    };
    assert!(
        any_in(&pixels, scene.width, inner, theme.background.0),
        "the overview keeps text boxes"
    );
}

#[test]
fn the_group_overview_shows_groups_as_blocks_and_every_note_over_them() {
    use notegraph_core::grid;
    use notegraph_core::jsoncanvas::COLUMN_GAP;
    let (mut doc, root, child) = linked_document(&["first"]);
    let alone = doc.create_page();
    doc.page_mut(&alone).unwrap().insert("Alone\nits text");
    // A group round the root's and the child's cells.
    let cells = grid::cells(&doc);
    let (group_id, _) = grid::add_group(&mut doc, cells[&root], cells[&child]);
    doc.set_group_label(&group_id, Some("Plan".into()));
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.zoom = GROUP_OVERVIEW_ZOOM * 0.8;
    assert_eq!(view.stage(), Stage::GroupOverview);
    let nodes = view.nodes(&scene);
    assert_eq!(
        nodes.len(),
        3,
        "every note, the grouped ones over their block"
    );
    assert!(nodes.iter().any(|n| n.page == alone));
    assert_eq!(view.groups(&scene).len(), 1);
    let group = doc.group(&group_id).unwrap();
    // The group's label is an editable tag on the block's upper left
    // edge, outside the box.
    let tags = view.group_tags(&scene, None);
    assert_eq!(tags.len(), 1);
    let (_, grect) = view.groups(&scene)[0];
    let tag = &tags[0];
    assert!((tag.rect.x - grect.x).abs() < 1.0, "left aligned");
    assert!(
        (tag.rect.bottom() - grect.y).abs() < 1.0,
        "outside, above the top edge"
    );
    assert_eq!(tag.text, "Plan");
    // Clicking it starts editing the label.
    assert_eq!(
        view.group_tag_at(&scene, None, tag.rect.x + 1.0, tag.rect.y + 1.0),
        Some((group_id.clone(), 0))
    );
    // Group borders sit exactly on the snap grid's bisecting lines.
    let scale = m.px(1000.0) / 1000.0 * view.zoom;
    let pitch_x = nodes[0].rect.w + COLUMN_GAP as f32 * scale;
    let pitch_y = nodes[0].rect.h + notegraph_core::jsoncanvas::ROW_GAP as f32 * scale;
    let line_x =
        |col: i64| (view.origin.0 + col as f32 * pitch_x - COLUMN_GAP as f32 * scale / 2.0).round();
    let line_y = |row: i64| {
        (view.origin.1 + row as f32 * pitch_y
            - notegraph_core::jsoncanvas::ROW_GAP as f32 * scale / 2.0)
            .round()
    };
    let (_, grect) = view.groups(&scene)[0];
    // Pixel rounding in the pitch: within a pixel of the line.
    assert!((grect.x - line_x(group.from.col)).abs() <= 1.0, "left edge");
    assert!((grect.y - line_y(group.from.row)).abs() <= 1.0, "top edge");
    assert!(
        (grect.right() - line_x(group.to.col + 1)).abs() <= 1.0,
        "right edge"
    );
    assert!(
        (grect.bottom() - line_y(group.to.row + 1)).abs() <= 1.0,
        "bottom edge"
    );
    // In the plain overview, every note is still drawn.
    view.zoom = OVERVIEW_ZOOM * 0.8;
    assert_eq!(view.stage(), Stage::Overview);
    assert_eq!(view.nodes(&scene).len(), 3);
}

#[test]
fn groups_are_boxes_round_their_cells_at_every_zoom() {
    use notegraph_core::grid::{self, Cell};
    let (mut doc, root, child) = linked_document(&["first"]);
    let (id, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 1, row: 0 });
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    scene.wallpaper = notegraph_core::settings::Wallpaper::Solid(
        notegraph_core::settings::Fill::Named("surface"),
    );
    let mut view = GraphView::new(&scene);
    view.zoom_at(&scene, 0.5, (0.0, 0.0));
    for overview in [false, true] {
        if overview {
            view.zoom_at(&scene, 0.3, (0.0, 0.0));
            assert!(view.reflowed());
        }
        let nodes = view.nodes(&scene);
        let groups = view.groups(&scene);
        assert_eq!(groups.len(), 1);
        let (gid, rect) = &groups[0];
        assert_eq!(gid, &id);
        for note in [&root, &child] {
            let r = nodes.iter().find(|n| n.page == *note).unwrap().rect;
            assert!(rect.x < r.x && rect.right() > r.right(), "round {note:?}");
            assert!(rect.y < r.y && rect.bottom() > r.bottom());
        }
        // Its background is the group, and so is a note in it.
        let inside = (rect.x + 2.0, rect.y + 2.0);
        assert_eq!(view.group_at(&scene, inside.0, inside.1), Some(id.clone()));
        let note = nodes[0].rect;
        let on_note = view.group_at(&scene, note.x + 5.0, note.y + 5.0);
        assert_eq!(on_note, Some(id.clone()));
        assert_eq!(view.group_at(&scene, rect.x - 5.0, rect.y - 5.0), None);
        // Framed in the border color, as it has none of its own.
        let (w, h) = (scene.width as usize, scene.height as usize);
        let mut pixels = vec![0; w * h];
        view.draw(
            &mut Canvas::new(&mut pixels, w, h),
            &mut fonts,
            &scene,
            &Editing::default(),
        );
        let top = Rect {
            h: 1.0,
            w: 20.0,
            x: rect.x + 10.0,
            ..*rect
        };
        assert!(any_in(&pixels, scene.width, top, theme.border.0), "framed");
    }
}

#[test]
fn a_group_is_filled_with_its_own_background_under_its_label() {
    use notegraph_core::grid::{self, Cell};
    use notegraph_core::settings::{Fill, Wallpaper};
    use notegraph_core::Color;
    let (mut doc, root, _) = linked_document(&["first"]);
    let (id, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 1, row: 0 });
    let own = Color(0x123456);
    doc.set_group_background(&id, Some(Wallpaper::Solid(Fill::Hex(own))));
    doc.set_group_label(&id, Some("Plans".into()));
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    scene.wallpaper = Wallpaper::Solid(Fill::Named("surface"));
    let mut view = GraphView::new(&scene);
    view.zoom_at(&scene, 0.5, (0.0, 0.0));
    let rect = view.groups(&scene)[0].1;
    let nodes = view.nodes(&scene);
    let note = nodes[0].rect;
    let (w, h) = (scene.width as usize, scene.height as usize);
    let draw = |view: &GraphView, scene: &Scene, fonts: &mut Fonts| {
        let mut pixels = vec![0; w * h];
        let cache = std::cell::RefCell::new(crate::graph::MapBackdrop::default());
        let editing = Editing {
            backdrop: Some(&cache),
            ..Editing::default()
        };
        view.draw(&mut Canvas::new(&mut pixels, w, h), fonts, scene, &editing);
        pixels
    };
    // Between its frame and its first note: its own color.
    let margin = Rect {
        x: rect.x + 4.0,
        y: note.y - 2.0,
        w: 1.0,
        h: 1.0,
    };
    let below = Rect {
        y: rect.bottom() + 10.0,
        ..margin
    };
    let pixels = draw(&view, &scene, &mut fonts);
    assert!(any_in(&pixels, scene.width, margin, own.0));
    assert!(
        !any_in(&pixels, scene.width, below, own.0),
        "the map's outside"
    );
    // Its name on a tab above the frame.
    let tab = Rect {
        x: rect.x,
        y: rect.y - 30.0,
        w: 60.0,
        h: 30.0,
    };
    let plain = [theme.background.0, theme.border.0, theme.surface.0];
    let texts = (tab.y as usize..tab.bottom() as usize)
        .flat_map(|y| (tab.x as usize..tab.right() as usize).map(move |x| y * w + x))
        .filter(|&i| !plain.contains(&pixels[i]))
        .count();
    assert!(texts > 20, "labelled");
    assert!(
        any_in(&pixels, scene.width, tab, theme.background.0),
        "on a tab"
    );
    // Previewed as the map's in its picker: no fill of its own.
    let preview = Scene {
        group_background: Some((&id, None)),
        ..scene.clone()
    };
    let pixels = draw(&view, &preview, &mut fonts);
    assert!(!any_in(&pixels, scene.width, margin, own.0));
    // A texture: drawn from tiles, inside the box only.
    let mut textured = doc.clone();
    textured.set_group_background(&id, Some(Wallpaper::Stipple));
    let scene = Scene {
        document: &textured,
        ..scene.clone()
    };
    let pixels = draw(&view, &scene, &mut fonts);
    let surface = theme.surface.0;
    let inside = Rect {
        x: rect.x + 3.0,
        y: rect.y + 3.0,
        w: rect.w - 6.0,
        h: note.y - rect.y - 6.0,
    };
    assert!(!only(&pixels, scene.width, inside, surface), "stippled");
    assert!(only(&pixels, scene.width, below, surface), "not beyond");
    // Its box just below the window, its tab still shows. A label
    // with a line break from another app is drawn on one line.
    let mut broken = doc.clone();
    broken.set_group_label(&id, Some("Pl\nans".into()));
    let short = Scene {
        document: &broken,
        height: rect.y - 2.0,
        ..scene
    };
    let (w, h) = (short.width as usize, short.height as usize);
    let mut pixels = vec![0; w * h];
    view.draw(
        &mut Canvas::new(&mut pixels, w, h),
        &mut fonts,
        &short,
        &Editing::default(),
    );
    let band = Rect {
        x: rect.x,
        y: rect.y - 20.0,
        w: 60.0,
        h: 18.0,
    };
    assert!(
        any_in(&pixels, short.width, band, theme.background.0),
        "tab"
    );
}

/// How long the map takes to draw a frame of 500 notes, at full size,
/// zoomed out and in the overview:
/// `cargo test --release -p notegraph-gui time_map_frames -- --ignored --nocapture`.
#[test]
#[ignore]
fn time_map_frames() {
    let mut doc = Document::new();
    let mut ids = vec![doc.pages()[0].id().clone()];
    let text = "A paragraph of a few words, long enough to wrap once or twice.";
    doc.page_mut(&ids[0]).unwrap().insert("Root");
    for i in 1..500 {
        let parent = ids[(i - 1) / 2].clone();
        let page = doc.page_mut(&parent).unwrap();
        page.apply(EditCommand::Newline, 90);
        page.insert(text);
        let line = page.paragraphs().count() - 1;
        let child = doc.create_linked_page(&parent, line).unwrap();
        let body = format!("Note {i}\n{text}\n{text}\n{text}");
        doc.page_mut(&child).unwrap().insert(&body);
        ids.push(child);
    }
    let ws = workspace(&doc, &ids[0]);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    scene.width = 1920.0;
    scene.height = 1080.0;
    let (w, h) = (1920, 1080);
    let mut pixels = vec![0; w * h];
    let cache = std::cell::RefCell::new(crate::graph::MapBackdrop::default());
    let editing = Editing {
        backdrop: Some(&cache),
        ..Editing::default()
    };
    let mut view = GraphView::new(&scene);
    for (name, zoom) in [("full size", 1.0), ("half", 0.5), ("overview", 0.25)] {
        view.zoom_at(&scene, zoom / view.zoom, (960.0, 540.0));
        let mut canvas = Canvas::new(&mut pixels, w, h);
        view.draw(&mut canvas, &mut fonts, &scene, &editing);
        let started = std::time::Instant::now();
        for _ in 0..10 {
            view.draw(&mut canvas, &mut fonts, &scene, &editing);
        }
        let ms = started.elapsed().as_secs_f64() * 100.0;
        println!("{ms:7.2} ms  {name} (zoom {:.2})", view.zoom);
    }
}

#[test]
fn a_group_drawn_in_the_overview_takes_the_cells_its_rectangle_touches() {
    let (doc, root, child) = linked_document(&["first"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    scene.wallpaper = notegraph_core::settings::Wallpaper::Solid(
        notegraph_core::settings::Fill::Named("surface"),
    );
    let mut view = GraphView::new(&scene);
    assert_eq!(
        view.group_cells(
            &scene,
            &Rect {
                x: 0.0,
                y: 0.0,
                w: 9.0,
                h: 9.0
            }
        ),
        None,
        "full size"
    );
    view.zoom_at(&scene, 0.3, (0.0, 0.0));
    let nodes = view.nodes(&scene);
    let (a, b) = (
        nodes.iter().find(|n| n.page == root).unwrap().rect,
        nodes.iter().find(|n| n.page == child).unwrap().rect,
    );
    // From inside the root's cell to just inside the child's: both.
    let drag = Rect {
        x: a.x + a.w / 2.0,
        y: a.y + 1.0,
        w: b.x + 2.0 - (a.x + a.w / 2.0),
        h: 2.0,
    };
    let cells = view.group_cells(&scene, &drag).unwrap();
    use notegraph_core::grid::Cell;
    assert_eq!(cells, (Cell { col: 0, row: 0 }, Cell { col: 1, row: 0 }));
    // In the gap between them: none.
    let gap = Rect {
        x: a.right() + 2.0,
        w: 2.0,
        ..drag
    };
    assert_eq!(view.group_cells(&scene, &gap), None);
    // While drawn, those cells are highlighted on the snap grid: the
    // highlight box inverts the pixels under it.
    let (w, h) = (scene.width as usize, scene.height as usize);
    let mut pixels = vec![0; w * h];
    let editing = Editing {
        grouping: Some(Some(drag)),
        ..Editing::default()
    };
    view.draw(
        &mut Canvas::new(&mut pixels, w, h),
        &mut fonts,
        &scene,
        &editing,
    );
    let inverted = theme.surface.0 ^ 0x00ff_ffff;
    let outside = Rect {
        x: b.right() + 50.0,
        w: 2.0,
        y: a.y + 4.0,
        h: 3.0,
    };
    assert!(!any_in(&pixels, scene.width, outside, inverted));
    let edge = Rect {
        x: a.x - 2.0,
        w: 2.0,
        y: a.y + a.h / 2.0,
        h: 1.0,
    };
    assert!(
        !only(&pixels, scene.width, edge, theme.surface.0),
        "highlighted"
    );
}

#[test]
fn dragging_a_map_notes_thumb_scrolls_it() {
    let lines: Vec<String> = (0..60).map(|i| format!("line {i}")).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (doc, root, _) = linked_document(&refs);
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let top = |view: &GraphView| {
        let nodes = view.nodes(&scene);
        nodes.into_iter().find(|n| n.page == root).unwrap().top
    };
    let bar = view.note_scrollbar(&scene, &root).unwrap();
    view.drag_note_thumb(&scene, &root, bar.track.bottom());
    let end = view
        .nodes(&scene)
        .into_iter()
        .find(|n| n.page == root)
        .unwrap();
    assert_eq!(-end.top, end.range, "to the end");
    view.drag_note_thumb(&scene, &root, bar.track.y - 50.0);
    assert_eq!(top(&view), 0.0, "back to the top");
}

#[test]
fn the_note_typed_into_in_the_map_is_framed_in_selection_dashes() {
    let (doc, root, child) = linked_document(&["first"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    // A plain background: the textured one is random and can hold
    // any theme color, beside the frames checked here.
    scene.wallpaper = notegraph_core::settings::Wallpaper::Solid(
        notegraph_core::settings::Fill::Named("surface"),
    );
    let mut view = GraphView::new(&scene);
    // The child in the window, right of the root.
    view.origin.0 += -100.0;
    let (w, h) = (scene.width as usize, scene.height as usize);
    let mut pixels = vec![0; w * h];
    let editing = Editing {
        note: Some(&child),
        ..Editing::default()
    };
    view.draw(
        &mut Canvas::new(&mut pixels, w, h),
        &mut fonts,
        &scene,
        &editing,
    );
    let frame = view.nodes(&scene)[1].rect;
    // Dashes of selection between the note's own color, the border's,
    // twice as thick as the border.
    let bw = border_width(&m);
    let edge = Rect {
        x: frame.x + 2.0 * bw - 1.0,
        w: 1.0,
        ..frame
    };
    assert!(any_in(&pixels, scene.width, edge, theme.selection.0));
    assert!(any_in(&pixels, scene.width, edge, theme.border.0));
    // Only beside the cursor's paragraph, "body": not along the top,
    // nor beside the title.
    let top = Rect {
        h: 2.0 * bw,
        ..frame
    };
    assert!(!any_in(&pixels, scene.width, top, theme.selection.0), "top");
    let title = Rect {
        h: m.line_height(),
        ..edge
    };
    assert!(
        !any_in(&pixels, scene.width, title, theme.selection.0),
        "title"
    );
    let within = Rect {
        x: frame.x + 2.0 * bw,
        y: frame.y + 2.0 * bw,
        w: 1.0,
        h: frame.h - 4.0 * bw,
    };
    assert!(!any_in(&pixels, scene.width, within, theme.selection.0));
    // And so is its link to the main note.
    let main = view.nodes(&scene)[0].rect;
    let gap = Rect {
        x: main.right() + 1.0,
        y: main.y,
        w: frame.x - main.right() - 2.0,
        h: main.h,
    };
    assert!(any_in(&pixels, scene.width, gap, theme.selection.0), "link");
    // In dashes, between the link's own color.
    assert!(any_in(&pixels, scene.width, gap, theme.info.0), "dashed");

    // Zoomed out the note stays selected.
    view.zoom_at(&scene, 0.3, (0.0, 0.0));
    assert!(view.reflowed());
    let mut pixels = vec![0; w * h];
    view.draw(
        &mut Canvas::new(&mut pixels, w, h),
        &mut fonts,
        &scene,
        &editing,
    );
    let frame = view.nodes(&scene)[1].rect;
    let edge = Rect { w: 1.0, ..frame };
    assert!(
        any_in(&pixels, scene.width, edge, theme.selection.0),
        "zoomed out"
    );
}

#[test]
fn colored_notes_and_links_are_drawn_in_their_colors_in_the_map() {
    let (mut doc, root, child) = linked_document(&["first"]);
    doc.page_mut(&root).unwrap().set_color(Some("2".into()));
    let link = doc.connections(&root, 1)[0].link;
    doc.set_link_color(link, Some("#123456".into()));
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    // A plain background: the textured one is random and can hold
    // any theme color, beside the frames checked here.
    scene.wallpaper = notegraph_core::settings::Wallpaper::Solid(
        notegraph_core::settings::Fill::Named("surface"),
    );
    let mut view = GraphView::new(&scene);
    // Both notes in the window: the linked one starts past its right
    // edge.
    view.origin.0 -= 300.0;
    let (w, h) = (scene.width as usize, scene.height as usize);
    let mut pixels = vec![0; w * h];
    view.draw(
        &mut Canvas::new(&mut pixels, w, h),
        &mut fonts,
        &scene,
        &Editing::default(),
    );
    let nodes = view.nodes(&scene);
    let (main, other) = (nodes[0].rect, nodes[1].rect);
    // The top edge: linked paragraphs keep their info marks at the sides.
    let edge = |r: Rect| Rect { h: 1.0, ..r };
    assert!(any_in(&pixels, scene.width, edge(main), theme.canvas[1].0));
    assert!(
        !any_in(&pixels, scene.width, edge(main), theme.info.0),
        "color over info"
    );
    assert!(
        any_in(&pixels, scene.width, edge(other), theme.border.0),
        "uncolored"
    );
    let gap = Rect {
        x: main.right() + 1.0,
        y: main.y,
        w: other.x - main.right() - 2.0,
        h: main.h,
    };
    assert!(
        any_in(&pixels, scene.width, gap, 0x123456),
        "link in its own color"
    );
    let _ = child;
}

#[test]
fn a_previewed_color_shows_in_place_of_the_notes_or_links_own() {
    let (mut doc, root, child) = linked_document(&["first"]);
    doc.page_mut(&root).unwrap().set_color(Some("2".into()));
    let link = doc.connections(&root, 1)[0].link;
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let root_page = doc.page(&root).unwrap();
    let child_page = doc.page(&child).unwrap();
    assert_eq!(scene.page_color(root_page), Some("2"));
    let preview = Scene {
        recolor: Some(Recolor {
            page: Some(&root),
            link: None,
            group: None,
            color: Some(PRESETS[4]),
        }),
        ..scene.clone()
    };
    assert_eq!(preview.page_color(root_page), Some("5"));
    assert_eq!(preview.page_color(child_page), None, "others keep theirs");
    assert_eq!(note_color(&preview, root_page), Some(theme.canvas[4].0));
    let cleared = Scene {
        recolor: Some(Recolor {
            page: None,
            link: Some(link),
            group: None,
            color: None,
        }),
        ..scene.clone()
    };
    assert_eq!(cleared.page_color(root_page), Some("2"));
    assert_eq!(cleared.link_color(LinkRef::Doc(link)), None);
    let linked = Scene {
        recolor: Some(Recolor {
            page: None,
            link: Some(link),
            group: None,
            color: Some(PRESETS[0]),
        }),
        ..scene.clone()
    };
    assert_eq!(
        link_color(&linked, Some(LinkRef::Doc(link))),
        Some(theme.canvas[0].0)
    );
}

#[test]
fn zooming_fonts_resizes_them_in_place_and_back() {
    let mut fonts = fonts();
    fonts.set_size(16.0, 14.0);
    fonts.zoom(0.25);
    assert_eq!(fonts.regular.px(), 4.0);
    assert_eq!(fonts.info.face_mut().px(), 3.5);
    fonts.zoom(1.0);
    assert_eq!((fonts.regular.px(), fonts.title().px()), (16.0, 16.0));
    assert_eq!(fonts.info.face_mut().px(), 14.0);
}

#[test]
fn the_canvas_is_surface_stippled_with_five_theme_colors() {
    let (doc, root, _) = linked_document(&["first"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let view = GraphView::new(&scene);
    let (w, h) = (scene.width as usize, scene.height as usize);
    let mut pixels = vec![0; w * h];
    view.draw(
        &mut Canvas::new(&mut pixels, w, h),
        &mut fonts,
        &scene,
        &Editing::default(),
    );
    // The strip left of the notes is empty canvas.
    let left = view.nodes(&scene)[0].rect.x as usize;
    let top: Vec<u32> = pixels
        .chunks(w)
        .flat_map(|row| row[..left].iter().copied())
        .collect();
    let count = |color: u32| top.iter().filter(|&&p| p == color).count();
    let surface = count(theme.surface.0);
    let layers = [
        theme.background,
        theme.border,
        theme.selection,
        theme.info,
        theme.important,
    ];
    for color in layers {
        let dots = count(color.0);
        assert!(dots > 0 && surface > 4 * dots, "{dots} dots on {surface}");
    }
}

#[test]
fn layout_has_a_one_column_gutter_with_the_scrollbars_against_it() {
    let m = test_metrics();
    let one = Layout::new(1000.0, 500.0, false, 0.0, GUTTER_COLUMNS, &m);
    assert_eq!(one.main.x, 0.0);
    assert_eq!(one.main_bar.x, one.main.right());
    assert_eq!(one.gutter.x, one.main_bar.right());
    assert_eq!(one.gutter.right(), 1000.0);
    // One column, and a strip for the outline (2) and its gap (4) on
    // each side.
    assert_eq!(one.gutter.w, 10.0 + 2.0 * 6.0);
    assert_eq!((one.right, one.right_bar, one.top), (None, None, None));

    let two = Layout::new(1000.0, 500.0, true, 0.0, GUTTER_COLUMNS, &m);
    let (bar, right) = (two.right_bar.unwrap(), two.right.unwrap());
    assert_eq!(two.gutter.x, two.main_bar.right());
    assert_eq!(bar.x, two.gutter.right());
    assert_eq!(right.x, bar.right());
    assert_eq!(right.right(), 1000.0);

    let top = Layout::new(1000.0, 500.0, true, 30.0, EXPANDED_GUTTER_COLUMNS, &m);
    assert_eq!(
        top.top.unwrap(),
        Rect {
            x: 0.0,
            y: 0.0,
            w: 1000.0,
            h: 30.0
        }
    );
    for column in [top.main, top.main_bar, top.gutter, top.right.unwrap()] {
        assert_eq!((column.y, column.bottom()), (30.0, 500.0), "below the bar");
    }
}

#[test]
fn focus_mode_centres_the_text_column_and_hides_the_chrome() {
    let m = test_metrics();
    let (doc, root, _) = linked_document(&["first", "second"]);
    let ws = workspace(&doc, &root);
    let theme = Theme::default();
    let base = scene(&doc, &ws, &m, &theme);
    let focused = Scene {
        focus_mode: FocusMode::On,
        ..base.clone()
    };
    let screen = Screen::default();
    // A page 80% of the window wide, centred in it, text at a
    // comfortable measure inside.
    let frame = screen.frame(&focused, Pane::Primary).unwrap();
    assert_eq!(frame.columns, FOCUS_COLUMNS);
    assert_eq!(
        frame.clip,
        Rect {
            x: 100.0,
            y: 0.0,
            w: 800.0,
            h: 600.0
        }
    );
    assert_eq!(frame.x, 100.0 + 16.0);
    // No expanded section, and the wrap width follows the column.
    assert!(screen.frame(&focused, Pane::Section).is_none());
    assert_eq!(screen.columns(&focused, Pane::Primary), FOCUS_COLUMNS);
    // Off: the usual panels, starting at the window's left edge.
    let normal = screen.frame(&base, Pane::Primary).unwrap();
    assert_eq!(normal.clip.x, 0.0);
    assert_ne!(normal.clip, frame.clip);
    // A narrow window narrows the column rather than overflowing:
    // 80% of 300 is 240 wide, centred with 30 pixels each side.
    let narrow = Scene {
        width: 300.0,
        focus_mode: FocusMode::On,
        ..base.clone()
    };
    let frame = screen.frame(&narrow, Pane::Primary).unwrap();
    assert_eq!(
        frame.clip,
        Rect {
            x: 30.0,
            y: 0.0,
            w: 240.0,
            h: 600.0
        }
    );
    assert!(frame.columns < FOCUS_COLUMNS);
}

#[test]
fn title_completion_rows_sit_below_the_title_over_the_text() {
    let m = test_metrics();
    let theme = Theme::default();
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    let page = doc.page_mut(&root).unwrap();
    page.insert("Ru\nbody");
    page.set_cursor(Cursor { line: 0, col: 2 });
    for title in ["Rust", "Trust"] {
        let id = doc.create_page();
        doc.page_mut(&id).unwrap().insert(title);
    }
    let ws = workspace(&doc, &root);
    let completion = TitleCompletion::refresh(None, &doc, &root).unwrap();
    let base = scene(&doc, &ws, &m, &theme);
    let shown = Scene {
        completion: Some(&completion),
        ..base.clone()
    };
    let screen = Screen::default();
    let rows = screen.completion_rows(&shown);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].y, rows[0].bottom(), "one under another");
    let (x, y) = (rows[0].x + 1.0, rows[0].y + 1.0);
    // Where the body's text is without the list, the first option.
    assert!(matches!(screen.hit(&base, x, y), Hit::Text { .. }));
    assert_eq!(screen.hit(&shown, x, y), Hit::Completion(0));
    let (x, y) = (rows[1].x + 1.0, rows[1].y + 1.0);
    assert_eq!(screen.hit(&shown, x, y), Hit::Completion(1));
    assert!(screen.completion_rows(&base).is_empty());
}

#[test]
fn focus_mode_hit_testing_follows_the_centred_column() {
    let m = test_metrics();
    let (doc, root, _) = linked_document(&["first", "second"]);
    let ws = workspace(&doc, &root);
    let theme = Theme::default();
    let base = scene(&doc, &ws, &m, &theme);
    let focused = Scene {
        focus_mode: FocusMode::On,
        ..base.clone()
    };
    let screen = Screen::default();
    // Inside the page: a text hit in the primary pane, the same one
    // a drag would get.
    let hit = screen.hit(&focused, 500.0, 60.0);
    let Hit::Text { pane, cursor } = &hit else {
        panic!("expected a text hit, got {hit:?}");
    };
    assert_eq!(*pane, Pane::Primary);
    assert_eq!(
        *cursor,
        screen
            .text_at(&focused, Pane::Primary, 500.0, 60.0)
            .unwrap()
    );
    // Just inside the page's left edge, still text; outside it
    // (where the normal layout's gutter and panels would be), nothing.
    assert!(matches!(
        screen.hit(&focused, 101.0, 300.0),
        Hit::Text { .. }
    ));
    assert_eq!(screen.hit(&focused, 99.0, 300.0), Hit::Nothing);
    assert_eq!(screen.hit(&focused, 10.0, 300.0), Hit::Nothing);
    // Off: the same point in the left margin is the main panel's text.
    assert!(matches!(screen.hit(&base, 10.0, 300.0), Hit::Text { .. }));
}

#[test]
fn focus_mode_scrolls_only_the_centred_column_with_the_wheel() {
    let m = test_metrics();
    let (doc, root, _) = linked_document(&["first", "second"]);
    let ws = workspace(&doc, &root);
    let theme = Theme::default();
    let base = scene(&doc, &ws, &m, &theme);
    let focused = Scene {
        focus_mode: FocusMode::On,
        ..base.clone()
    };
    let mut screen = Screen::default();
    screen.scroll_by(&focused, 500.0, 300.0, 10.0);
    assert_eq!(screen.scroll(&focused, Panel::Main), 10.0);
    // Outside the column the wheel does nothing.
    screen.scroll_by(&focused, 10.0, 300.0, 10.0);
    assert_eq!(screen.scroll(&focused, Panel::Main), 10.0);
    // Off: the wheel over the main panel scrolls it, as usual.
    screen.scroll_by(&base, 10.0, 300.0, 10.0);
    assert!(screen.scroll(&base, Panel::Main) > 0.0);
}

#[test]
fn focus_mode_draws_the_frame_and_what_is_outside_it() {
    let m = test_metrics();
    let (mut doc, root, _) = linked_document(&["first", "second"]);
    doc.page_mut(&root).unwrap().set_color(Some("2".into()));
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let theme = Theme::default();
    let base = scene(&doc, &ws, &m, &theme);
    // Framed: the frame filled and stroked in the note's own color,
    // the background color everywhere.
    let framed = Scene {
        focus_mode: FocusMode::On,
        ..base.clone()
    };
    let screen = Screen::default();
    let frame = screen.frame(&framed, Pane::Primary).unwrap().clip;
    // A strip of the frame below the text, and the margin left of it.
    let inner = Rect {
        x: frame.x + 4.0,
        y: 400.0,
        w: frame.w - 8.0,
        h: 100.0,
    };
    let outside = Rect {
        x: 0.0,
        y: 0.0,
        w: frame.x - 4.0,
        h: base.height,
    };
    let mut screen = Screen::default();
    let pixels = render(&framed, &mut fonts, &mut screen, &Hit::Nothing);
    // Nothing but the background color, anywhere outside the text.
    assert!(
        only(&pixels, framed.width, inner, theme.background.0),
        "the column in the background color"
    );
    assert!(
        only(&pixels, framed.width, outside, theme.background.0),
        "the background color outside the column too"
    );
    assert!(
        !any_in(
            &pixels,
            framed.width,
            Rect {
                x: frame.x,
                y: frame.y,
                w: 3.0,
                h: frame.h
            },
            theme.border.0
        ),
        "no border stroked"
    );
    // The column is about 80% of the window wide, centred, and runs
    // the full height.
    assert!((frame.w - framed.width * 0.8).abs() < 1.0);
    assert!((frame.x - (framed.width - frame.w) / 2.0).abs() < 1.0);
    assert_eq!(frame.y, 0.0);
    assert_eq!(frame.h, framed.height);
    // Even with a wallpaper set, focus mode draws only the
    // background color.
    let textured = Scene {
        focus_mode: FocusMode::On,
        wallpaper: Wallpaper::Weave,
        ..base.clone()
    };
    let mut screen = Screen::default();
    let pixels = render(&textured, &mut fonts, &mut screen, &Hit::Nothing);
    assert!(
        only(&pixels, textured.width, outside, theme.background.0),
        "the wallpaper is not drawn in focus mode"
    );
}

#[test]
fn page_layout_stacks_title_then_paragraphs() {
    let m = test_metrics();
    let (doc, root, _) = linked_document(&["short", "a paragraph long enough to wrap"]);
    let layout = page_layout(doc.page(&root).unwrap(), 20, &m);
    let [title, first, second] = &layout.lines[..] else {
        unreachable!()
    };
    assert_eq!(
        (title.top, title.bottom),
        (0.0, TITLE_H),
        "a first heading's size"
    );
    assert_eq!(title.scale, 1.5);
    assert_eq!(title.inset.columns, 2, "room for the # ");
    assert_eq!(first.top, TITLE_H + TITLE_GAP);
    assert_eq!(second.top, first.bottom + PARAGRAPH_GAP);
    assert_eq!(second.rows.len(), 2);
}

#[test]
fn headings_are_larger_and_wrap_sooner_by_level() {
    let m = test_metrics();
    let text = "a heading long enough to wrap";
    let paragraphs = [
        format!("# {text}"),
        format!("## {text}"),
        format!("### {text}"),
        format!("#### {text}"),
        text.to_owned(),
    ];
    let paragraphs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
    let (doc, root, _) = linked_document(&paragraphs);
    let layout = page_layout(doc.page(&root).unwrap(), 40, &m);
    let scales: Vec<f32> = layout.lines[1..].iter().map(|l| l.scale).collect();
    assert_eq!(scales, [1.5, 1.3, 1.15, 1.0, 1.0]);
    let h1 = &layout.lines[1];
    assert_eq!(h1.rows.len(), 2, "26 columns at 1.5 times");
    assert_eq!(h1.bottom - h1.top, 2.0 * 30.0);
    assert_eq!(layout.lines[5].rows.len(), 1);
    // A click lands on the larger columns.
    let area = TextArea {
        layout: &layout,
        x: 0.0,
        origin: 0.0,
        clip: Rect {
            x: 0.0,
            y: 0.0,
            w: 1000.0,
            h: 1000.0,
        },
    };
    let cursor = area.cursor_at(3.0 * 15.0, h1.top + 5.0, &m);
    assert_eq!(cursor, Cursor { line: 1, col: 3 });
}

#[test]
fn clicking_text_places_the_cursor() {
    let (doc, root, _) = linked_document(&["first", "second"]);
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let scene = scene(&doc, &ws, &m, &theme);
    let y = PADDING + TITLE_H + TITLE_GAP + 5.0;
    let x = PADDING + 2.0 * 10.0;
    assert_eq!(
        Screen::default().hit(&scene, x, y),
        Hit::Text {
            pane: Pane::Primary,
            cursor: Cursor { line: 1, col: 2 }
        }
    );
}

#[test]
fn the_gutter_beside_a_paragraph_is_its_band() {
    let (doc, root, _) = linked_document(&["first", "", "third"]);
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let scene = scene(&doc, &ws, &m, &theme);
    let screen = Screen::default();
    let gutter = scene.layout().gutter;
    let first = PADDING + TITLE_H + TITLE_GAP + 5.0;
    let band = |line| Hit::Band {
        side: Side::Main,
        line,
    };
    // Nothing expanded: all of the gutter is the main side's.
    for x in [gutter.x + 2.0, gutter.right() - 2.0] {
        assert_eq!(screen.hit(&scene, x, first), band(1));
    }
    assert_eq!(screen.hit(&scene, gutter.x + 2.0, PADDING + 5.0), band(0));
    let empty = first + 20.0 + PARAGRAPH_GAP;
    assert_eq!(
        screen.hit(&scene, gutter.x + 2.0, empty),
        Hit::Nothing,
        "empty paragraph"
    );
}

#[test]
fn sections_list_the_current_paragraphs_connections_centred() {
    let (doc, root, child) = linked_document(&["first", "second"]);
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let scene = scene(&doc, &ws, &m, &theme);
    let screen = Screen::default();
    let shown = screen.section(&scene, 0).unwrap();
    assert_eq!((shown.page, shown.line), (child, 0));
    let layout = scene.layout();
    let panel = layout.right.unwrap();
    let (stacks, sections) = screen.panel_boxes(&scene, &layout);
    let section = &sections[0];
    // The linked stack's header comes first: the two are centred.
    let counts: Vec<_> = stacks.iter().map(|s| (s.stack, s.count)).collect();
    assert_eq!(
        counts,
        [(Stack::Recent, 0), (Stack::Linked, 1)],
        "both headed"
    );
    assert!(stacks[1].header.bottom() <= section.rect.y);
    let (above, below) = (
        stacks[0].header.y - panel.y,
        panel.bottom() - section.rect.bottom(),
    );
    assert!(above > 100.0, "a short note does not fill the panel");
    assert!((above - below).abs() <= 1.0, "it sits in the middle");
    let (x, y) = (panel.x + 20.0, section.rect.y + section.rect.h / 2.0);
    assert_eq!(screen.hit(&scene, x, y), Hit::Section(0));
    assert_eq!(screen.hit(&scene, x, panel.y + 5.0), Hit::Nothing);
}

#[test]
fn a_sections_label_box_follows_its_title_in_the_header() {
    let (mut doc, root, _) = linked_document(&["first"]);
    let link = doc.links()[0].id;
    doc.set_label(link, "a reason");
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let scene = scene(&doc, &ws, &m, &theme);
    let screen = Screen::default();
    let layout = scene.layout();
    let header = screen.sections(&scene, &layout)[0].header;
    let labels = screen.labels(&scene, &layout);
    assert_eq!(labels.len(), 1);
    let rect = labels[0].rect;
    // Past the scrollbar column the header runs over.
    let title_end = header.x + SCROLLBAR + SECTION_PAD + "Child ".len() as f32 * 10.0;
    assert_eq!(rect.x, title_end, "after the title");
    assert!(rect.y >= header.y && rect.bottom() <= header.bottom());
    assert_eq!(
        rect.w,
        label_width(LABEL_MIN_COLUMNS, &m),
        "at least 15 wide"
    );
    let hit = screen.hit(&scene, rect.x + LABEL_PAD + 1.0, rect.y + LABEL_PAD + 1.0);
    assert_eq!(
        hit,
        Hit::Label {
            link: LinkRef::Doc(link),
            cursor: Cursor { line: 0, col: 0 }
        }
    );
}

#[test]
fn the_info_line_bridges_blank_lines_but_not_trailing_ones() {
    let (mut doc, root, child) = linked_document(&["first"]);
    // Child: "Child", "body", "", "after", "", "".
    doc.page_mut(&child).unwrap().insert("\n\nafter\n\n");
    let page = doc.page(&child);
    let rows: Vec<(usize, f32, f32)> = (0..6)
        .map(|i| (i, i as f32 * 20.0, i as f32 * 20.0 + 10.0))
        .collect();
    let all = Rect {
        x: 0.0,
        y: 0.0,
        w: 100.0,
        h: 1000.0,
    };
    assert_eq!(text_spans(page, &rows, 0, all), [(0.0, 70.0)], "whole note");
    assert_eq!(text_spans(page, &rows, 1, all), [(20.0, 30.0)]);
    let clipped = Rect { y: 25.0, ..all };
    assert_eq!(text_spans(page, &rows, 1, clipped), [(25.0, 30.0)]);

    // The main note's selected paragraph and a collapsed section's
    // linked one are marked beside the gutter.
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let scene = scene(&doc, &ws, &m, &theme);
    let screen = Screen::default();
    let layout = scene.layout();
    assert_eq!(screen.sections(&scene, &layout).len(), 1);
    let kinds = |spans: Vec<EdgeSpan>| spans.iter().map(|s| s.kind).collect::<Vec<_>>();
    let section = screen.section_edge_spans(&scene, &layout);
    assert_eq!(kinds(section), [EdgeKind::Linked]);
    let main = screen.main_edge_spans(&scene, &layout);
    assert_eq!(kinds(main), [EdgeKind::Selected]);
}

#[test]
fn note_colors_edge_the_gutter_and_link_colors_dash_the_sections() {
    let (mut doc, root, child) = linked_document(&["first"]);
    doc.page_mut(&root).unwrap().set_color(Some("2".into()));
    doc.page_mut(&child).unwrap().set_color(Some("5".into()));
    let link = doc.connections(&root, 1)[0].link;
    doc.set_link_color(link, Some("1".into()));
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let scene = scene(&doc, &ws, &m, &theme);
    let screen = Screen::default();
    let layout = scene.layout();
    let parts = |spans: Vec<EdgeSpan>| {
        let mut parts: Vec<_> = spans.iter().map(|s| (s.kind, s.color)).collect();
        parts.sort_by_key(|&(kind, _)| kind as u8);
        parts
    };
    let main = parts(screen.main_edge_spans(&scene, &layout));
    assert_eq!(
        main,
        [
            (EdgeKind::Selected, None),
            (EdgeKind::Note, Some(theme.canvas[1].0))
        ],
        "the main note's edge in its color; its selected paragraph as ever"
    );
    let section = parts(screen.section_edge_spans(&scene, &layout));
    assert_eq!(
        section,
        [
            (EdgeKind::Linked, Some(theme.canvas[0].0)),
            (EdgeKind::Note, Some(theme.canvas[4].0))
        ],
        "the section's edge in its note's color, its linked text dashed in the link's"
    );
    let ranked = screen.section_edge_spans(&scene, &layout);
    let best = ranked.iter().min_by_key(|s| s.rank()).unwrap();
    assert_eq!(
        best.kind,
        EdgeKind::Linked,
        "dashes show over the note's edge"
    );
}

#[test]
fn a_sections_note_color_stays_off_the_outlines_corners() {
    let (mut doc, root, child) = linked_document(&["first"]);
    doc.page_mut(&child).unwrap().set_color(Some("5".into()));
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen::default();
    let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    let layout = scene.layout();
    let section = screen.sections(&scene, &layout)[0].body;
    let color = theme.canvas[4].0;
    let radius = m.px(CORNER_RADIUS).round();
    // The outline's right side of the gutter, and its turns across.
    let x0 = (layout.gutter.x + layout.gutter.w / 2.0) as usize;
    let x1 = section.x as usize + 4 * radius as usize;
    let colored = |y: usize| (x0..x1).any(|x| pixels[y * scene.width as usize + x] == color);
    let middle = (section.y + section.h / 2.0) as usize;
    // Between the linked text's dashes, wherever they fall.
    let gap = DASH as usize;
    assert!(
        colored(middle) || colored(middle + gap),
        "the straight edge is colored"
    );
    let top = section.y as usize;
    let ends = (top.saturating_sub(radius as usize * 2)..top + radius as usize)
        .chain((section.bottom() - radius) as usize..(section.bottom() + radius) as usize);
    for y in ends {
        assert!(!colored(y), "row {y}: no color by the corners");
    }
}

/// A linked canvas, `c1`, with a note "Other" at its column 0 and a
/// note "Far" three columns right and two rows down, colored `color`.
fn linked_canvas(color: &str) -> crate::graph::LoadedCanvas {
    let mut other = notegraph_core::jsoncanvas::Canvas::default();
    let other_root = other.document.pages()[0].id().clone();
    let page = other.document.page_mut(&other_root).unwrap();
    page.insert("Other");
    page.set_color(Some(color.into()));
    let far = other.document.create_page();
    other.document.page_mut(&far).unwrap().insert("Far");
    notegraph_core::grid::move_note(
        &mut other.document,
        &far,
        notegraph_core::grid::Cell { col: 3, row: 2 },
    );
    crate::graph::LoadedCanvas {
        id: NodeId::from("c1"),
        file: "other.canvas".into(),
        path: "/notes/other.canvas".into(),
        wallpaper: notegraph_core::settings::Wallpaper::Stipple,
        canvas: other,
    }
}

/// The borders between canvases, wherever they are.
fn all_borders(view: &GraphView, scene: &Scene) -> Vec<crate::graph::canvases::ShownBorder> {
    let everywhere = Rect {
        x: -1e7,
        y: -1e7,
        w: 2e7,
        h: 2e7,
    };
    view.canvas_map(scene).borders(&everywhere)
}

/// The x of the first border running down.
fn border_x(view: &GraphView, scene: &Scene) -> f32 {
    all_borders(view, scene)
        .into_iter()
        .find(|b| b.vertical)
        .expect("a border between the canvases")
        .at
}

#[test]
fn linked_canvases_sit_beside_this_one_one_free_space_past_their_notes() {
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let scene = Scene {
        canvases: &others,
        ..scene(&doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene);
    view.origin = (0.0, 0.0);
    view.zoom = OVERVIEW_ZOOM * 0.8;
    let map = view.canvas_map(&scene);
    assert_eq!(map.canvases.len(), 2);
    assert!(map.canvases[0].is_current());
    let borders = all_borders(&view, &scene);
    assert_eq!(borders.len(), 1, "one border, on for ever up and down");
    let border = borders[0].at;
    // Columns are as far apart as the two linked notes.
    let nodes = view.nodes(&scene);
    let xs: Vec<f32> = nodes.iter().map(|n| n.rect.x).collect();
    let first = xs.iter().copied().fold(f32::INFINITY, f32::min);
    let pitch = xs
        .iter()
        .copied()
        .filter(|x| *x > first)
        .fold(f32::INFINITY, f32::min)
        - first;
    let last = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let free = (border - last) / pitch;
    assert!(
        (1.0..2.0).contains(&free),
        "one free column, then the gap: {free}"
    );
    // The linked canvas's first note is as far past the border.
    let (canvas, _) = view
        .neighbour_note_at(&scene, border + 1.5 * pitch, 2.0)
        .expect("the linked canvas's note is there");
    assert_eq!(canvas.as_str(), "c1");
    assert_eq!(view.canvas_at(&scene, border - 1.0, 0.0), NodeId::from(""));
    assert_eq!(
        view.canvas_at(&scene, border + 1.0, 0.0),
        NodeId::from("c1")
    );
    assert_eq!(view.canvas_at(&scene, -1e6, 1e6), NodeId::from(""));
    assert_eq!(view.canvas_at(&scene, 1e6, -1e6), NodeId::from("c1"));
}

/// A right click over a linked canvas, at any zoom, names that
/// canvas (which the app then makes the active one), and the active
/// canvas's background is the scene's, the active file's setting
/// that the map menu's Background action writes.
#[test]
fn a_linked_canvases_background_menu_targets_and_shows_it() {
    use notegraph_core::settings::Wallpaper;
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let slots = [
        notegraph_core::multicanvas::CanvasSlot {
            canvas: String::new(),
            cell: notegraph_core::grid::Cell { col: 0, row: 0 },
        },
        notegraph_core::multicanvas::CanvasSlot {
            canvas: "c1".into(),
            cell: notegraph_core::grid::Cell { col: 1, row: 0 },
        },
    ];
    let scene0 = Scene {
        canvases: &others,
        canvas_slots: &slots,
        completion: None,
        ..scene(&doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene0);
    view.origin = (0.0, 0.0);
    for zoom in [
        crate::graph::CANVAS_OVERVIEW_ZOOM * 0.8,
        crate::graph::CANVAS_OVERVIEW_ZOOM * 1.2,
        crate::graph::OVERVIEW_ZOOM * 0.8,
    ] {
        view.zoom = zoom;
        // The point the app would right-click: the linked canvas's middle.
        let core = view.canvas_map(&scene0).canvases[1].core;
        let (x, y) = (core.x + core.w / 2.0, core.y + core.h / 2.0);
        // open_map_menu's decision: the canvas under the pointer.
        let at = view.canvas_at(&scene0, x, y);
        let linked = (!at.as_str().is_empty()).then_some(at);
        assert_eq!(linked.as_ref().map(|id| id.as_str()), Some("c1"));
    }
    // The active canvas (the scene's own, `""`) is drawn on the
    // scene's background: the active file's setting, which Background
    // writes, whichever file is active.
    let scene2 = Scene {
        canvases: &others,
        canvas_slots: &slots,
        completion: None,
        wallpaper: Wallpaper::Marble,
        ..scene(&doc, &ws, &m, &theme)
    };
    let map = view.canvas_map(&scene2);
    let current = map.canvases.iter().find(|c| c.is_current()).unwrap();
    assert_eq!(current.wallpaper, Wallpaper::Marble);
}

#[test]
fn a_note_moved_near_the_border_pushes_it_out() {
    let (mut doc, root, child, _) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let border = |doc: &Document| {
        let scene = Scene {
            canvases: &others,
            ..scene(doc, &ws, &m, &theme)
        };
        let mut view = GraphView::new(&scene);
        view.origin = (0.0, 0.0);
        view.zoom = OVERVIEW_ZOOM * 0.8;
        border_x(&view, &scene)
    };
    let before = border(&doc);
    let cell = notegraph_core::grid::Cell { col: 2, row: 0 };
    notegraph_core::grid::move_note(&mut doc, &child, cell);
    assert!(border(&doc) > before, "the border moved out with the note");
}

#[test]
fn a_note_dragged_past_the_border_lands_in_the_canvas_beyond() {
    use crate::graph::Dragged;
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let scene = Scene {
        canvases: &others,
        ..scene(&doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene);
    view.origin = (0.0, 0.0);
    view.zoom = OVERVIEW_ZOOM * 0.8;
    let here = NodeId::from("");
    let rect = view
        .nodes(&scene)
        .into_iter()
        .find(|n| n.page == root)
        .unwrap()
        .rect;
    let (to, cell) = view
        .drop_target(&scene, &here, Dragged::Note(&root), (0.0, 0.0))
        .unwrap();
    assert_eq!((to.as_str(), cell.col), ("", 0), "not moved: where it was");
    let past = (border_x(&view, &scene) - rect.x + 1.0, 0.0);
    let (to, cell) = view
        .drop_target(&scene, &here, Dragged::Note(&root), past)
        .unwrap();
    assert_eq!(to.as_str(), "c1", "over the linked canvas");
    assert_eq!(cell.col, -1, "in its margin, before its column 0");
}

#[test]
fn canvases_arranged_in_a_grid_go_above_and_below_each_other() {
    use notegraph_core::multicanvas::{CanvasSlot, Drop};
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let slots = [
        CanvasSlot {
            canvas: String::new(),
            cell: notegraph_core::grid::Cell { col: 0, row: 0 },
        },
        CanvasSlot {
            canvas: "c1".into(),
            cell: notegraph_core::grid::Cell { col: 0, row: 1 },
        },
    ];
    let scene = Scene {
        canvases: &others,
        canvas_slots: &slots,
        completion: None,
        ..scene(&doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene);
    view.origin = (0.0, 0.0);
    view.zoom = OVERVIEW_ZOOM * 0.8;
    let borders = all_borders(&view, &scene);
    assert_eq!(borders.len(), 1);
    assert!(!borders[0].vertical, "a border across, between the rows");
    let y = borders[0].at;
    let bottom = view
        .nodes(&scene)
        .iter()
        .map(|n| n.rect.bottom())
        .fold(0.0, f32::max);
    assert!(y > bottom, "below this file's notes");
    assert_eq!(view.canvas_at(&scene, 0.0, y + 1.0), NodeId::from("c1"));
    let map = view.canvas_map(&scene);
    let core = map.canvases[1].core;
    let middle = core.y + core.h / 2.0;
    let here = NodeId::from("");
    // Down the middle third across: the outer thirds are beside it.
    let centre = core.x + core.w / 2.0;
    let drop = |y| view.canvas_drop(&scene, &here, centre, y).map(|(_, d)| d);
    assert_eq!(drop(middle), Some(Drop::Swap));
    assert_eq!(drop(core.y + core.h - 2.0), Some(Drop::Below));
    assert_eq!(drop(core.y + 2.0), Some(Drop::Above));
    assert_eq!(
        view.canvas_drop(&scene, &here, 0.0, 0.0),
        None,
        "onto itself"
    );
}

#[test]
fn empty_linked_canvases_still_get_a_place() {
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let others = [crate::graph::LoadedCanvas {
        canvas: notegraph_core::jsoncanvas::Canvas::default(),
        ..linked_canvas("2")
    }];
    let scene = Scene {
        canvases: &others,
        ..scene(&doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene);
    view.zoom = crate::graph::CANVAS_OVERVIEW_ZOOM * 0.8;
    assert_eq!(view.canvas_map(&scene).canvases.len(), 2);
    assert_eq!(all_borders(&view, &scene).len(), 1);
}

#[test]
fn linked_canvases_are_drawn_beside_this_one_behind_an_inverted_border() {
    use notegraph_core::settings::{Fill, Wallpaper};
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let plain = Wallpaper::Solid(Fill::Named("surface"));
    let ground = theme.surface.0;
    for other_bg in [plain, Wallpaper::Solid(Fill::Named("background"))] {
        let others = [crate::graph::LoadedCanvas {
            wallpaper: other_bg,
            ..linked_canvas("2")
        }];
        let scene = Scene {
            canvases: &others,
            wallpaper: plain,
            ..scene(&doc, &ws, &m, &theme)
        };
        let same = other_bg == plain;
        for zoom in [
            OVERVIEW_ZOOM * 0.5,
            crate::graph::CANVAS_OVERVIEW_ZOOM * 0.8,
        ] {
            let mut view = GraphView::new(&scene);
            view.origin = (0.0, 0.0);
            view.zoom = zoom;
            // The border near the window's left edge.
            view.origin.0 -= border_x(&view, &scene) - 200.0;
            let border = border_x(&view, &scene);
            let (w, h) = (scene.width as usize, scene.height as usize);
            let mut pixels = vec![0; w * h];
            view.draw(
                &mut Canvas::new(&mut pixels, w, h),
                &mut fonts,
                &scene,
                &Editing::default(),
            );
            let beyond = Rect {
                x: border + 1.0,
                y: 0.0,
                w: scene.width - border - 1.0,
                h: scene.height,
            };
            assert!(
                any_in(&pixels, scene.width, beyond, theme.canvas[1].0),
                "the linked canvas's colored note shows past the border at zoom {zoom}"
            );
            let row = |y: usize, x: f32| pixels[y * w + x as usize];
            let inverted = !ground & 0xff_ffff;
            let t = crate::view::border_width(&m).round();
            let top = 2;
            if same {
                assert_eq!(row(top, border - 1.0), inverted, "an inverted band");
                assert_eq!(row(top, border + t - 1.0), inverted);
                assert_eq!(row(top, border - t - 1.0), ground, "two frames each side");
            } else {
                assert_eq!(
                    row(top, border - 1.0),
                    ground,
                    "no band: the backgrounds part them"
                );
            }
            // The names against the border, only in the canvas overview.
            let framed = (0..h).any(|y| row(y, border - t - 2.0) == theme.info.0);
            let canvases = zoom < crate::graph::CANVAS_OVERVIEW_ZOOM;
            assert_eq!(
                framed, canvases,
                "this file's name beside the border at zoom {zoom}"
            );
        }
    }
}

#[test]
fn links_between_canvases_are_drawn_across_the_border() {
    use notegraph_core::multicanvas::{LinkEdge, LinkEnd};
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let other_root = others[0].canvas.document.pages()[0].id().clone();
    let edges = [LinkEdge {
        id: "x1".into(),
        from: LinkEnd {
            file: "/test.canvas".into(),
            note: root.clone(),
            line: 0,
        },
        to: LinkEnd {
            file: "/notes/other.canvas".into(),
            note: other_root,
            line: 0,
        },
        label: String::new(),
    }];
    let plain = notegraph_core::settings::Wallpaper::Solid(notegraph_core::settings::Fill::Named(
        "surface",
    ));
    let draw = |link_edges: &[LinkEdge], fonts: &mut Fonts| {
        let scene = Scene {
            canvases: &others,
            link_edges,
            wallpaper: plain,
            ..scene(&doc, &ws, &m, &theme)
        };
        let mut view = GraphView::new(&scene);
        view.zoom = OVERVIEW_ZOOM * 0.5;
        view.origin = (20.0, 20.0);
        let (w, h) = (scene.width as usize, scene.height as usize);
        let mut pixels = vec![0; w * h];
        let mut canvas = Canvas::new(&mut pixels, w, h);
        view.draw(&mut canvas, fonts, &scene, &Editing::default());
        (pixels, border_x(&view, &scene))
    };
    let (without, border) = draw(&[], &mut fonts);
    let (with, _) = draw(&edges, &mut fonts);
    assert_ne!(without, with, "the link is drawn");
    let w = scene(&doc, &ws, &m, &theme).width as usize;
    let changed: Vec<usize> = (0..with.len()).filter(|&i| with[i] != without[i]).collect();
    assert!(
        changed
            .iter()
            .any(|&i| ((i % w) as f32 - border).abs() < 5.0),
        "it crosses the border"
    );
    assert!(changed
        .iter()
        .any(|&i| with[i] == theme.info.0 || with[i] == theme.dim.0));
}

/// An inter-canvas link's label box, on a map with one labelled edge.
fn cross_label_scene() -> (
    Document,
    Workspace,
    Metrics,
    Theme,
    [crate::graph::LoadedCanvas; 1],
    [notegraph_core::multicanvas::LinkEdge; 1],
    NodeId,
) {
    use notegraph_core::multicanvas::{LinkEdge, LinkEnd};
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let other_root = others[0].canvas.document.pages()[0].id().clone();
    let edges = [LinkEdge {
        id: "x1".into(),
        from: LinkEnd {
            file: "/test.canvas".into(),
            note: root,
            line: 0,
        },
        to: LinkEnd {
            file: "/notes/other.canvas".into(),
            note: other_root.clone(),
            line: 0,
        },
        label: "done".into(),
    }];
    (doc, ws, m, theme, others, edges, other_root)
}

#[test]
fn cross_file_links_show_as_sections_of_the_right_panel() {
    use notegraph_core::multicanvas::{LinkEdge, LinkEnd};
    let (doc, ws, m, theme, mut others, edges, other_root) = cross_label_scene();
    let other_far = others[0].canvas.document.pages()[1].id().clone();
    // The same edge kept in both files (as older files did) shows one section, and an
    // edge between the current line's note and another file's shows
    // too; one at another line, or wholly in the other file, does not.
    others[0].canvas.link_edges.push(edges[0].clone());
    let mut extra = edges.to_vec();
    extra.push(LinkEdge {
        id: "x2".into(),
        from: LinkEnd {
            file: "/test.canvas".into(),
            note: doc.pages()[0].id().clone(),
            line: 3,
        },
        to: LinkEnd {
            file: "/notes/other.canvas".into(),
            note: other_far.clone(),
            line: 0,
        },
        label: String::new(),
    });
    extra.push(LinkEdge {
        id: "x3".into(),
        from: LinkEnd {
            file: "/notes/other.canvas".into(),
            note: other_root,
            line: 0,
        },
        to: LinkEnd {
            file: "/notes/other.canvas".into(),
            note: other_far,
            line: 0,
        },
        label: String::new(),
    });
    let scene = Scene {
        canvases: &others,
        link_edges: &extra,
        ..scene(&doc, &ws, &m, &theme)
    };
    let shown = scene.shown();
    let cross: Vec<&Shown> = shown
        .iter()
        .filter(|s| matches!(&s.link, Some(LinkRef::Edge(_))))
        .collect();
    assert_eq!(cross.len(), 1, "only the edge on the cursor's line");
    assert_eq!(cross[0].link, Some(LinkRef::Edge("x1".into())));
    assert_eq!(cross[0].line, 0);
}

#[test]
fn a_lone_note_linked_to_another_file_has_the_right_panel() {
    use notegraph_core::multicanvas::{LinkEdge, LinkEnd};
    let mut doc = Document::new();
    let note = doc.pages()[0].id().clone();
    doc.page_mut(&note)
        .unwrap()
        .insert("Idea\n12-12-2026 15:22");
    let ws = workspace(&doc, &note);
    let m = test_metrics();
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let other_root = others[0].canvas.document.pages()[0].id().clone();
    let edges = [LinkEdge {
        id: "x1".into(),
        from: LinkEnd {
            file: "/test.canvas".into(),
            note: note.clone(),
            line: 0,
        },
        to: LinkEnd {
            file: "/notes/other.canvas".into(),
            note: other_root.clone(),
            line: 1,
        },
        label: String::new(),
    }];
    let alone = scene(&doc, &ws, &m, &theme);
    assert!(
        alone.layout().right.is_none(),
        "one note, no links: no panel"
    );
    let scene = Scene {
        canvases: &others,
        link_edges: &edges,
        ..scene(&doc, &ws, &m, &theme)
    };
    assert!(scene.layout().right.is_some());
    let shown = scene.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!((&shown[0].page, shown[0].line), (&other_root, 1));
}

#[test]
fn a_linked_canvases_note_section_is_openable_in_the_editor() {
    use notegraph_core::multicanvas::{LinkEdge, LinkEnd};
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let other_root = others[0].canvas.document.pages()[0].id().clone();
    let edges = [LinkEdge {
        id: "x1".into(),
        from: LinkEnd {
            file: "/test.canvas".into(),
            note: root,
            line: 0,
        },
        to: LinkEnd {
            file: "/notes/other.canvas".into(),
            note: other_root.clone(),
            line: 0,
        },
        label: String::new(),
    }];
    let scene = Scene {
        canvases: &others,
        link_edges: &edges,
        ..scene(&doc, &ws, &m, &theme)
    };
    // The cross-file section names a note that is not in the active
    // document but is in a linked canvas: a double-click on it opens
    // it in the editor by making that canvas the active one, exactly
    // like a section of the root canvas opens in the main panel.
    let section = scene
        .shown()
        .into_iter()
        .find(|s| s.page == other_root)
        .expect("the linked canvas's note is a section");
    assert_eq!(section.link, Some(LinkRef::Edge("x1".into())));
    assert!(doc.page(&section.page).is_none(), "not in the active file");
    assert!(
        scene.page_any(&section.page).is_some(),
        "but openable via the linked canvas"
    );
}

#[test]
fn a_cross_file_links_label_is_clicked_to_edit_it() {
    use crate::graph::MapHit;
    let (doc, ws, m, theme, others, edges, _) = cross_label_scene();
    let scene = Scene {
        canvases: &others,
        link_edges: &edges,
        ..scene(&doc, &ws, &m, &theme)
    };
    let view = GraphView::new(&scene);
    let rects = view.cross_link_label_rects(&scene);
    assert_eq!(rects.len(), 1, "one labelled edge");
    let (id, rect) = &rects[0];
    let (canvas, hit) = view.hit_any(&scene, (rect.x + 1.0, rect.y + 1.0), None, None);
    assert_eq!(canvas, None, "the label belongs to no one canvas");
    assert!(
        matches!(&hit, MapHit::Label(LinkRef::Edge(e), _) if e == id),
        "the edge's own label: {hit:?}"
    );
}

#[test]
fn a_click_at_full_size_lands_in_a_linked_canvas_note_too() {
    use crate::graph::MapHit;
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let other_root = others[0].canvas.document.pages()[0].id().clone();
    let scene = Scene {
        canvases: &others,
        ..scene(&doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene);
    view.zoom = 1.0;
    view.origin = (0.0, 0.0);
    // Pan so the linked canvas's first note is in the window.
    let border = border_x(&view, &scene);
    view.origin.0 -= border;
    let map = view.canvas_map(&scene);
    let (x, y) = (
        map.canvases[1].content.0 + 10.0,
        map.canvases[1].content.1 + 10.0,
    );
    let (canvas, hit) = view.hit_any(&scene, (x, y), None, None);
    assert_eq!(canvas, Some(NodeId::from("c1")));
    assert!(matches!(hit, MapHit::Note(id, _) if id == other_root));
    // This file's notes are hit as before, with no canvas.
    let (x, y) = (view.origin.0 + 10.0, view.origin.1 + 10.0);
    let (canvas, hit) = view.hit_any(&scene, (x, y), None, None);
    assert_eq!(canvas, None);
    assert!(matches!(hit, MapHit::Note(id, _) if id == root));
}

#[test]
fn pins_hold_a_linked_canvas_note_too() {
    use crate::graph::MapHit;
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let other_root = others[0].canvas.document.pages()[0].id().clone();
    let pins = [notegraph_core::session::Pin {
        note: other_root.clone(),
        at: (0.5, 0.5),
    }];
    let scene = Scene {
        canvases: &others,
        pins: &pins,
        ..scene(&doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene);
    view.zoom = 1.0;
    view.origin = (0.0, 0.0);
    let (x, y) = (scene.width / 2.0 + 10.0, scene.height / 2.0 + 10.0);
    let (canvas, hit) = view.hit_any(&scene, (x, y), None, None);
    assert_eq!(canvas, Some(NodeId::from("c1")), "drawn at its pin");
    assert!(matches!(hit, MapHit::Note(id, _) if id == other_root));
}

#[test]
fn the_canvas_overview_names_each_canvas_once() {
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let mut third = linked_canvas("3");
    third.id = NodeId::from("c2");
    third.file = "third.canvas".into();
    third.path = "/notes/third.canvas".into();
    let others = [linked_canvas("2"), third];
    let scene = Scene {
        canvases: &others,
        ..scene(&doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene);
    view.zoom = crate::graph::CANVAS_OVERVIEW_ZOOM * 0.6;
    view.origin = (10.0, 200.0);
    let map = view.canvas_map(&scene);
    assert_eq!(
        all_borders(&view, &scene).len(),
        2,
        "three canvases in a row"
    );
    let labels = view.canvas_labels(&scene, &map);
    let mut named: Vec<usize> = labels.iter().map(|(i, ..)| *i).collect();
    named.sort_unstable();
    assert_eq!(named, vec![0, 1, 2], "each canvas named once: {labels:?}");
}

#[test]
fn notes_the_color_of_their_group_block_are_drawn_dim_on_it() {
    use notegraph_core::grid;
    let (mut doc, root, child, _) = grid_document();
    let cells = grid::cells(&doc);
    grid::add_group(&mut doc, cells[&root], cells[&child]);
    // The child keeps a color of its own; the root has none, as the
    // group has none: both are drawn in `border`.
    doc.page_mut(&child).unwrap().set_color(Some("2".into()));
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = Scene {
        wallpaper: notegraph_core::settings::Wallpaper::Solid(
            notegraph_core::settings::Fill::Named("surface"),
        ),
        ..scene(&doc, &ws, &m, &theme)
    };
    for zoom in [
        GROUP_OVERVIEW_ZOOM * 0.8,
        crate::graph::CANVAS_OVERVIEW_ZOOM * 0.8,
    ] {
        let mut view = GraphView::new(&scene);
        view.zoom = zoom;
        view.origin = (40.0, 40.0);
        let (w, h) = (scene.width as usize, scene.height as usize);
        let mut pixels = vec![0; w * h];
        view.draw(
            &mut Canvas::new(&mut pixels, w, h),
            &mut fonts,
            &scene,
            &Editing::default(),
        );
        let middle = |id: &NodeId| {
            let r = view
                .nodes(&scene)
                .into_iter()
                .find(|n| n.page == *id)
                .unwrap()
                .rect;
            pixels[(r.y + r.h / 2.0) as usize * w + (r.x + r.w / 2.0) as usize]
        };
        assert_eq!(
            middle(&root),
            theme.dim.0,
            "on its group's block, dim at {zoom}"
        );
        assert_eq!(
            middle(&child),
            theme.canvas[1].0,
            "a color of its own stays at {zoom}"
        );
    }
}

#[test]
fn panning_keeps_a_linked_canvas_note_in_frame_as_well() {
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let others = [linked_canvas("2")];
    let scene = Scene {
        canvases: &others,
        ..scene(&doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene);
    view.zoom = OVERVIEW_ZOOM * 0.8;
    view.origin = (0.0, 0.0);
    // Panned far past everything, it comes back to the linked
    // canvas's notes, the last on the right, not this file's.
    view.origin.0 -= 1e5;
    view.keep_in_frame(&scene);
    assert!(view.nodes(&scene).iter().all(|n| n.rect.right() < 0.0));
    assert!(
        border_x(&view, &scene) < scene.width,
        "the linked canvas is in sight"
    );
}

#[test]
fn files_without_groups_still_pass_through_the_group_overview() {
    let (doc, root, ..) = grid_document();
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.zoom = GROUP_OVERVIEW_ZOOM * 0.8;
    assert_eq!(
        view.stage(),
        Stage::GroupOverview,
        "the canvas overview starts lower"
    );
}

#[test]
fn overlapping_group_borders_dash_in_both_colors_while_the_grid_shows() {
    use notegraph_core::grid;
    let (mut doc, root, child, _) = grid_document();
    let cells = grid::cells(&doc);
    // Two single-cell groups side by side: they share a border line.
    let (a, _) = grid::add_group(&mut doc, cells[&root], cells[&root]);
    let (b, _) = grid::add_group(&mut doc, cells[&child], cells[&child]);
    doc.set_group_color(&a, Some("4".into()));
    doc.set_group_color(&b, Some("5".into()));
    // Their own square theme draws the per-kind segments these check.
    doc.set_group_border(&a, Some(BorderTheme::Square));
    doc.set_group_border(&b, Some(BorderTheme::Square));
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.zoom = OVERVIEW_ZOOM * 0.8;
    let groups = view.groups(&scene);
    assert_eq!(groups.len(), 2);
    let (w, h) = (scene.width as usize, scene.height as usize);
    let mut pixels = vec![0; w * h];
    let mut canvas = Canvas::new(&mut pixels, w, h);
    view.draw_group_borders(
        &mut canvas,
        &scene,
        &groups,
        None,
        &[],
        crate::graph::frame_width(&m),
    );
    // The shared edge: the first box's right edge, the second's left.
    let shared_x = groups[0].1.right().round() as usize;
    let y0 = groups[0].1.y.round() as usize;
    let y1 = groups[0].1.bottom().round() as usize;
    let c4 = theme.canvas[3].0;
    let c5 = theme.canvas[4].0;
    let mut seen = (false, false);
    for y in y0..y1 {
        for x in shared_x..shared_x + 2 {
            match pixels[y * w + x] {
                p if p == c4 => seen.0 = true,
                p if p == c5 => seen.1 = true,
                _ => {}
            }
        }
    }
    assert!(seen.0 && seen.1, "the shared border dashes in both colors");
    // The group being dragged has no border drawn.
    let mut pixels = vec![0; w * h];
    let mut canvas = Canvas::new(&mut pixels, w, h);
    view.draw_group_borders(
        &mut canvas,
        &scene,
        &groups,
        Some(&a),
        &[],
        crate::graph::frame_width(&m),
    );
    let still = |y: usize, x: usize| pixels[y * w + x] == c4;
    assert!(
        !(y0..y1).any(|y| (shared_x..shared_x + 2).any(|x| still(y, x))),
        "the dragged group's border is not drawn"
    );
}

#[test]
fn group_borders_are_drawn_per_kind_solid_double_dashed_dotted() {
    use notegraph_core::grid::{self, GroupKind};
    let (mut doc, root, _, _) = grid_document();
    let cells = grid::cells(&doc);
    let (g, _) = grid::add_group(&mut doc, cells[&root], cells[&root]);
    // Its own square theme draws the per-kind segments these check.
    doc.set_group_border(&g, Some(BorderTheme::Square));
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let mut view = GraphView::new(&scene(&doc, &ws, &m, &theme));
    view.zoom = OVERVIEW_ZOOM * 0.8;
    // The group's box, the same whatever its kind; the window is
    // 1000x600 in tests.
    let rect = view.groups(&scene(&doc, &ws, &m, &theme))[0].1;
    let (w, h) = (1000usize, 600usize);
    let bw = crate::graph::frame_width(&m) as usize;
    let dash = m.px(DASH) as usize;
    let color = theme.border.0;
    // Across the box's top edge: how many pixels are filled, the
    // longest filled run, and how many rows the line is thick.
    let mut stats = Vec::new();
    for kind in GroupKind::ALL {
        doc.set_group_kind(&g, kind);
        let scene = scene(&doc, &ws, &m, &theme);
        let groups = view.groups(&scene);
        let mut pixels = vec![0; w * h];
        let mut canvas = Canvas::new(&mut pixels, w, h);
        view.draw_group_borders(&mut canvas, &scene, &groups, None, &[], bw as f32);
        let y = rect.y.round() as usize;
        let x0 = rect.x.round() as usize;
        let x1 = rect.right().round() as usize;
        // The edge's interior, clear of the vertical edges' corners.
        let ix0 = x0 + 2 * bw;
        let ix1 = x1 - 2 * bw;
        let mut filled = 0;
        let mut run = 0;
        let mut longest = 0;
        for x in ix0..ix1 {
            if pixels[y * w + x] == color {
                filled += 1;
                run += 1;
                longest = longest.max(run);
            } else {
                run = 0;
            }
        }
        let thick = (y..y + 2 * bw + 2)
            .filter(|&yy| (ix0..ix1).any(|x| pixels[yy * w + x] == color))
            .count();
        stats.push((kind, filled, ix1 - ix0, longest, thick));
    }
    let by = |kind| stats.iter().find(|(k, ..)| *k == kind).unwrap();
    // Freeform: one solid line as thick as the border width.
    assert_eq!(
        by(GroupKind::Freeform),
        &(
            GroupKind::Freeform,
            by(GroupKind::Freeform).1,
            by(GroupKind::Freeform).2,
            by(GroupKind::Freeform).1,
            bw
        ),
        "solid, full width"
    );
    // Row: a double line, twice as thick.
    assert_eq!(by(GroupKind::Row).4, 2 * bw, "double line");
    assert_eq!(by(GroupKind::Row).3, by(GroupKind::Row).1, "full width");
    // Column: dashed, so gaps and runs no longer than a dash.
    assert!(by(GroupKind::Column).1 < by(GroupKind::Column).2, "gaps");
    assert!(by(GroupKind::Column).3 <= dash, "dashes");
    // Stack: dotted, runs no longer than the border width.
    assert!(by(GroupKind::Stack).1 < by(GroupKind::Stack).2, "gaps");
    assert!(by(GroupKind::Stack).3 <= bw, "dots");
}

#[test]
fn group_borders_follow_the_groups_border_theme() {
    use notegraph_core::grid;
    let (mut doc, root, _, _) = grid_document();
    let cells = grid::cells(&doc);
    let (g, _) = grid::add_group(&mut doc, cells[&root], cells[&root]);
    let ws = workspace(&doc, &root);
    let theme = Theme::default();
    let draw = |group_theme: Option<BorderTheme>| {
        let mut doc = doc.clone();
        doc.set_group_border(&g, group_theme);
        let m = test_metrics();
        let scene = scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        view.zoom = OVERVIEW_ZOOM * 0.8;
        let groups = view.groups(&scene);
        let (w, h) = (1000usize, 600usize);
        let mut pixels = vec![0; w * h];
        let mut canvas = Canvas::new(&mut pixels, w, h);
        view.draw_group_borders(
            &mut canvas,
            &scene,
            &groups,
            None,
            &[],
            crate::graph::frame_width(&m),
        );
        (pixels, groups[0].1)
    };
    let color = theme.border.0;
    let at = |pixels: &[u32], x: usize, y: usize| pixels[y * 1000 + x];
    let bw = crate::graph::frame_width(&test_metrics()) as usize;
    // Rounded (the default): the box's corner pixel is left out, its
    // top edge's middle is drawn.
    let (pixels, rect) = draw(None);
    let (x, y) = (rect.x.round() as usize, rect.y.round() as usize);
    let mid_x = (rect.x + rect.w / 2.0).round() as usize;
    assert_eq!(at(&pixels, x, y), 0, "the corner is cut");
    assert_eq!(at(&pixels, mid_x, y), color, "the top edge is drawn");
    // Square: no inner line, corner drawn.
    let (pixels, rect) = draw(Some(BorderTheme::Square));
    let (x, y) = (rect.x.round() as usize, rect.y.round() as usize);
    let mid_x = (rect.x + rect.w / 2.0).round() as usize;
    assert_eq!(at(&pixels, x, y), color, "the corner is square");
    assert_eq!(at(&pixels, mid_x, y + 2 * bw), 0, "no inner line");
}

#[test]
fn a_groups_own_border_theme_is_drawn_over_the_default() {
    use notegraph_core::grid;
    let (mut doc, root, _, _) = grid_document();
    let cells = grid::cells(&doc);
    let (g, _) = grid::add_group(&mut doc, cells[&root], cells[&root]);
    // Its own field says square; the default is rounded.
    doc.set_group_border(&g, Some(BorderTheme::Square));
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.zoom = OVERVIEW_ZOOM * 0.8;
    let groups = view.groups(&scene);
    let (w, h) = (1000usize, 600usize);
    let mut pixels = vec![0; w * h];
    let mut canvas = Canvas::new(&mut pixels, w, h);
    view.draw_group_borders(
        &mut canvas,
        &scene,
        &groups,
        None,
        &[],
        crate::graph::frame_width(&m),
    );
    let rect = groups[0].1;
    let at = |x: usize, y: usize| pixels[y * w + x];
    let (x, y) = (rect.x.round() as usize, rect.y.round() as usize);
    assert_eq!(
        at(x, y),
        theme.border.0,
        "the group's own square theme draws the corner"
    );
}

#[test]
fn notes_in_a_group_are_placed_within_its_box_per_the_groups_kind() {
    use notegraph_core::grid::{self, Cell, GroupKind};
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root\none\ntwo");
    let a = doc.create_linked_page(&root, 1).unwrap();
    let b = doc.create_linked_page(&root, 2).unwrap();
    // Scattered over a 3x2 box: root (0,0), a (1,0), b (2,1).
    grid::move_note(&mut doc, &b, Cell { col: 2, row: 1 });
    let (g, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 2, row: 1 });
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let mut view = GraphView::new(&scene(&doc, &ws, &m, &theme));
    view.zoom = OVERVIEW_ZOOM * 0.8;
    let at = |doc: &Document, ids: [&NodeId; 3]| {
        let scene = scene(doc, &ws, &m, &theme);
        let nodes = view.nodes(&scene);
        ids.map(|id| nodes.iter().find(|n| &n.page == id).unwrap().rect)
    };
    // Freeform: the notes stay at their own cells, b below the others.
    let [r, n, c] = at(&doc, [&root, &a, &b]);
    assert_eq!(r.y, n.y);
    assert!(c.y > n.y, "b on the row below");
    // Row: all across the box's top row, left-to-right.
    doc.set_group_kind(&g, GroupKind::Row);
    let [r, n, c] = at(&doc, [&root, &a, &b]);
    assert!(r.y == n.y && n.y == c.y, "one row: {r:?} {n:?} {c:?}");
    assert!(r.x < n.x && n.x < c.x, "left-to-right");
    // Column: down the box's left, top-to-bottom.
    doc.set_group_kind(&g, GroupKind::Column);
    let [r, n, c] = at(&doc, [&root, &a, &b]);
    assert_eq!(r.x, n.x, "root and a in the left column");
    assert!(n.y > r.y, "a below root");
    assert!(c.y == r.y && c.x > r.x, "b wraps to the next column");
    // Stack: all piled at the box's top left cell.
    doc.set_group_kind(&g, GroupKind::Stack);
    let [r, n, c] = at(&doc, [&root, &a, &b]);
    assert!(
        r.x == n.x && n.x == c.x && r.y == n.y && n.y == c.y,
        "one pile"
    );
}

#[test]
fn in_overflow_only_the_visible_sections_show_bodies_ordered_by_the_stack() {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    let page = doc.page_mut(&root).unwrap();
    page.insert("Root\nshared line");
    page.set_cursor(Cursor { line: 1, col: 0 });
    let mut children = Vec::new();
    for i in 0..5 {
        let c = doc.create_linked_page(&root, 1).unwrap();
        doc.page_mut(&c)
            .unwrap()
            .insert(&format!("Child {i}\nbody {i}"));
        children.push(c);
    }
    let ws = workspace(&doc, &root);
    let m = test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    assert_eq!(scene.shown().len(), 5, "five sections: overflow at 3");
    let screen = Screen::default();
    // Without a stack, the first three in connection order are the
    // visible ones; the rest are titlebars only.
    let sections = screen.sections(&scene, &scene.layout());
    assert_eq!(sections.len(), 5);
    for (pos, s) in sections.iter().enumerate() {
        assert_eq!(s.body.h > 0.0, pos < 3, "section {pos}");
    }
    // Raising the cap above the count leaves every section in full.
    let wide = Scene {
        max_visible_sections: 5,
        ..scene.clone()
    };
    let sections = screen.sections(&wide, &wide.layout());
    assert!(sections.iter().all(|s| s.body.h > 0.0), "no overflow");
    // With a stack, the most recently expanded sections come first
    // and stay visible; the rest drop to titlebars.
    let stack = [(children[4].clone(), 0), (children[2].clone(), 0)];
    let stacked = Scene {
        section_stack: &stack,
        ..scene.clone()
    };
    let sections = screen.sections(&stacked, &stacked.layout());
    assert_eq!(sections[0].shown.page, children[4]);
    assert_eq!(sections[1].shown.page, children[2]);
    assert!(
        sections[..3].iter().all(|s| s.body.h > 0.0),
        "the stack's top three are visible"
    );
    assert!(
        sections[3..].iter().all(|s| s.body.h == 0.0),
        "the rest are titlebars only"
    );
    // The section indexes still name the original connection order.
    assert_eq!(sections[0].index, 4);
}

#[test]
fn the_recent_stack_lists_recently_edited_notes_above_the_linked_stack() {
    let (mut doc, root, child) = linked_document(&["first"]);
    // A note that is not connected to the current paragraph.
    let other = doc.create_page();
    doc.page_mut(&other).unwrap().insert("Other\nbody");
    // `other` was edited most recently, then `child`; the main note is
    // never its own section.
    let ws = Workspace::new(
        &doc,
        std::slice::from_ref(&root),
        &[other.clone(), root.clone(), child.clone()],
    );
    let (m, theme) = (test_metrics(), Theme::default());
    let scene = scene(&doc, &ws, &m, &theme);
    let shown = scene.shown();
    let pages: Vec<_> = shown.iter().map(|s| (s.page.clone(), s.stack)).collect();
    assert_eq!(
        pages,
        [
            (other.clone(), Stack::Recent),
            (child.clone(), Stack::Recent),
            (child.clone(), Stack::Linked),
        ],
        "recent ones first, most recent first; a note can be in both"
    );
    assert!(shown[..2].iter().all(|s| s.link.is_none() && s.line == 0));
    assert!(shown[2].link.is_some(), "the linked one keeps its link");
    let screen = Screen::default();
    let (stacks, sections) = screen.panel_boxes(&scene, &scene.layout());
    assert_eq!(
        stacks
            .iter()
            .map(|s| (s.stack, s.count))
            .collect::<Vec<_>>(),
        [(Stack::Recent, 2), (Stack::Linked, 1)]
    );
    assert!(stacks[0].header.bottom() <= sections[0].rect.y);
    assert!(sections[1].rect.bottom() <= stacks[1].header.y);
    assert!(stacks[1].header.bottom() <= sections[2].rect.y);
}

#[test]
fn the_recent_stacks_main_section_is_always_the_most_recent_note() {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root\nline");
    let mut notes = Vec::new();
    for i in 0..4 {
        let c = doc.create_page();
        doc.page_mut(&c)
            .unwrap()
            .insert(&format!("Note {i}\nbody {i}"));
        notes.push(c);
    }
    let ws = Workspace::new(&doc, std::slice::from_ref(&root), &notes);
    let (m, theme) = (test_metrics(), Theme::default());
    // An expansion stack naming another note does not reorder it.
    let stack = [(notes[2].clone(), 0)];
    let scene = Scene {
        max_visible_sections: 2,
        section_stack: &stack,
        ..scene(&doc, &ws, &m, &theme)
    };
    let screen = Screen::default();
    let sections = screen.sections(&scene, &scene.layout());
    assert_eq!(sections[0].shown.page, notes[0]);
    assert!(
        sections[0].rect.h > sections[1].rect.h,
        "the main one is the bigger: {} vs {}",
        sections[0].rect.h,
        sections[1].rect.h
    );
    assert!(sections[1].body.h > 0.0, "two shown in full");
    assert_eq!(sections[2].body.h, 0.0, "the rest are titlebars");
    // An even split: the two shown in full are as tall as each other.
    let mut stacks = Stacks::default();
    stacks.toggle_split(Stack::Recent);
    let even = Scene { stacks, ..scene };
    let sections = screen.sections(&even, &even.layout());
    assert_eq!(sections[0].rect.h, sections[1].rect.h);
}

#[test]
fn the_focused_stack_takes_the_main_share_and_hidden_ones_only_a_header() {
    let (mut doc, root, child) = linked_document(&["first"]);
    let long = (0..30)
        .map(|i| format!("paragraph {i}"))
        .collect::<Vec<_>>();
    doc.page_mut(&child)
        .unwrap()
        .insert(&format!("\n{}", long.join("\n")));
    let other = doc.create_page();
    doc.page_mut(&other)
        .unwrap()
        .insert(&format!("Other\n{}", long.join("\n")));
    let ws = Workspace::new(
        &doc,
        std::slice::from_ref(&root),
        std::slice::from_ref(&other),
    );
    let (m, theme) = (test_metrics(), Theme::default());
    let base = scene(&doc, &ws, &m, &theme);
    let screen = Screen::default();
    let height = |scene: &Scene, stack: Stack| -> f32 {
        let (_, sections) = screen.panel_boxes(scene, &scene.layout());
        sections
            .iter()
            .filter(|s| s.shown.stack == stack)
            .map(|s| s.rect.h)
            .sum()
    };
    // By default the recent stack is focused.
    assert!(height(&base, Stack::Recent) > 1.5 * height(&base, Stack::Linked));
    let mut stacks = Stacks::default();
    stacks.toggle_focus(Stack::Linked);
    let linked = Scene {
        stacks,
        ..base.clone()
    };
    assert!(height(&linked, Stack::Linked) > 1.5 * height(&linked, Stack::Recent));
    // Hidden: its header stays, its sections go.
    stacks.toggle_open(Stack::Recent);
    let hidden = Scene { stacks, ..base };
    let (boxes, sections) = screen.panel_boxes(&hidden, &hidden.layout());
    assert_eq!(boxes.len(), 2, "both headers");
    assert!(sections.iter().all(|s| s.shown.stack == Stack::Linked));
    assert!(hidden.shown().iter().all(|s| s.stack == Stack::Linked));
}

#[test]
fn stack_headers_have_links_for_their_viewing_mode() {
    let mut stacks = Stacks::default();
    let texts = |stacks: &Stacks, stack, count| {
        stack_links(stacks, stack, count)
            .into_iter()
            .map(|(_, t)| t)
            .collect::<Vec<_>>()
    };
    assert_eq!(texts(&stacks, Stack::Recent, 3), ["hide", "share", "even"]);
    assert_eq!(texts(&stacks, Stack::Linked, 1), ["hide", "focus"]);
    stacks.toggle_open(Stack::Recent);
    assert_eq!(texts(&stacks, Stack::Recent, 3), ["show"]);
    assert_eq!(texts(&stacks, Stack::Linked, 2), ["hide", "even"]);
}

#[test]
fn stack_header_links_are_drawn_and_hit() {
    let (doc, root, child) = linked_document(&["first"]);
    let ws = Workspace::new(&doc, std::slice::from_ref(&root), &[child]);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen::default();
    let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    let (hit, rect) = screen
        .pins
        .iter()
        .find(|(hit, _)| *hit == Hit::Stack(Stack::Linked, StackLink::Open))
        .cloned()
        .expect("the linked stack's hide link");
    assert!(any_in(&pixels, scene.width, rect, theme.info.0), "drawn");
    let (x, y) = (rect.x + 1.0, rect.y + rect.h / 2.0);
    assert_eq!(screen.hit(&scene, x, y), hit);
}

#[test]
fn an_expanded_section_goes_first_and_the_other_headers_lose_their_pins() {
    let (mut doc, root, _) = linked_document(&["first"]);
    let second = doc.create_linked_page(&root, 1).unwrap();
    doc.page_mut(&second).unwrap().insert("Second");
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    // Expand the section listed second.
    let shown = scene.shown();
    assert_eq!(shown.len(), 2);
    let expanded = Expanded {
        page: shown[1].page.clone(),
        link: shown[1].link.clone().and_then(|l| l.doc()),
        main_line: 1,
        line: 0,
        pinned: false,
        stack: Stack::Linked,
    };
    scene.expanded = Some(&expanded);
    let mut screen = Screen::default();
    render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    let layout = scene.layout();
    let sections = screen.sections(&scene, &layout);
    assert_eq!(sections.iter().map(|s| s.index).collect::<Vec<_>>(), [1, 0]);
    assert!(sections[0].expanded && sections[0].rect.y < sections[1].rect.y);
    assert!(sections[1].header.h > 0.0, "the other's header, below");
    let pins: Vec<_> = screen
        .pins
        .iter()
        .map(|(hit, _)| hit.clone())
        .filter(|hit| !matches!(hit, Hit::Stack(..)))
        .collect();
    assert_eq!(pins, [Hit::TogglePin], "only the top bar's");
}

#[test]
fn markdown_draws_syntax_dim_and_text_styled() {
    let (text, dim) = (1, 2);
    let spans = |line: &str| markdown_style(line, text, dim).spans;
    let heading = spans("# Title *x*");
    assert_eq!(heading[0], Span::new(0..2, dim, Face::Regular), "marker");
    assert_eq!(heading[1].face, Face::Bold);
    assert!(heading[1].underline, "h1 is underlined");
    assert_eq!(heading[3].face, Face::BoldItalic, "emphasis adds to it");
    let bullet = spans("  - item");
    assert_eq!(
        bullet.iter().map(|s| s.cols.clone()).collect::<Vec<_>>(),
        [0..2, 2..3, 3..4, 4..8]
    );
    assert_eq!((bullet[1].glyph, bullet[1].color), (Some('–'), dim));
    assert_eq!((bullet[3].face, bullet[3].color), (Face::Regular, text));
    let plain = spans("a **b**");
    assert_eq!(plain.len(), 4);
    assert_eq!(plain[2].face, Face::Bold);
    assert!(plain.iter().all(|s| !s.underline && s.glyph.is_none()));
}

#[test]
fn a_bullet_is_drawn_by_its_depth() {
    let glyph = |line: &str| {
        markdown_style(line, 1, 2)
            .spans
            .into_iter()
            .find_map(|s| s.glyph)
    };
    assert_eq!(glyph("- a"), Some('•'));
    assert_eq!(glyph("  - a"), Some('–'));
    assert_eq!(glyph("    * a"), Some('→'));
    assert_eq!(glyph("      + a"), Some('•'), "then round again");
    assert_eq!(glyph("  1. a"), None, "numbers keep their digits");
}

#[test]
fn a_task_draws_its_box_open_in_text_and_ticked_dim() {
    let (text, dim) = (1, 2);
    let spans = |line: &str| markdown_style(line, text, dim).spans;
    let open = spans("- [ ] milk");
    assert_eq!(
        open.iter().map(|s| s.cols.clone()).collect::<Vec<_>>(),
        [0..1, 1..2, 2..5, 5..6, 6..10]
    );
    assert_eq!(open[0].glyph, Some('•'));
    assert_eq!((open[2].check, open[2].color), (Some(false), text));
    assert_eq!(open[4].color, text);
    let done = spans("1. [x] eggs");
    let check = done.iter().find(|s| s.check.is_some()).unwrap();
    assert_eq!((check.cols.clone(), check.check), (3..6, Some(true)));
    assert!(done.iter().all(|s| s.color == dim), "done with");
}

#[test]
fn italic_faces_load_on_first_use() {
    let mut fonts = fonts();
    assert!(fonts.italic.is_none() && fonts.bold_italic.is_none());
    let width = fonts.face(Face::Italic).glyph('M').advance;
    assert!(fonts.italic.is_some());
    assert!(fonts.bold_italic.is_none(), "only what is drawn");
    assert_eq!(width, fonts.regular.glyph('M').advance, "monospace");
    fonts.face(Face::BoldItalic);
    assert!(fonts.bold_italic.is_some());
}

#[test]
fn list_items_hang_in_a_page() {
    let mut doc = Document::new();
    let id = doc.pages()[0].id().clone();
    let page = doc.page_mut(&id).unwrap();
    page.insert("Title\n- word word word word word\nplain words words words");
    let m = test_metrics();
    let layout = page_layout(doc.page(&id).unwrap(), 12, &m);
    assert_eq!(layout.lines[1].hang, 2, "under the item's text");
    assert_eq!(layout.lines[2].hang, 0);
    assert_eq!(layout.lines[0].hang, 0, "the title is not markdown");
}

#[test]
fn an_empty_label_shows_a_hint_on_the_surface() {
    let (doc, root, _) = linked_document(&["first"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen::default();
    let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    let labels = screen.labels(&scene, &scene.layout());
    let rect = labels[0].rect;
    let w = scene.width;
    assert!(any_in(&pixels, w, rect, theme.info.0), "+label");
    assert!(!any_in(&pixels, w, rect, theme.border.0), "no frame");
    assert!(!any_in(&pixels, w, rect, theme.background.0));

    // Focused, the box is left for the cursor.
    let scene = Scene {
        focus: Focus::Label(labels[0].link.clone()),
        ..scene.clone()
    };
    let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    assert!(!any_in(&pixels, w, rect, theme.info.0), "no hint");
}

#[test]
fn a_link_to_the_title_marks_the_whole_note() {
    let (mut doc, root, child) = linked_document(&["first", "second"]);
    doc.add_link((&root, 0), (&child, 1), "");
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let screen = Screen::default();
    let layout = scene.layout();
    let spans = screen.main_edge_spans(&scene, &layout);
    let title = spans.iter().find(|s| s.kind == EdgeKind::Linked).unwrap();
    let bands = screen.bands(&scene, Pane::Primary);
    let last = bands.iter().find(|b| b.line == 2).unwrap();
    assert!(
        title.bottom >= last.bottom - 1.0,
        "down to the last paragraph"
    );
}

#[test]
fn tables_draw_rules_over_their_pipes_and_a_bold_header() {
    let (text, dim): (Rgb, Rgb) = (1, 2);
    let header = table_style("| a *b* |", true, text, dim).spans;
    let glyphs: Vec<_> = header.iter().filter_map(|s| s.glyph).collect();
    assert_eq!(glyphs, [RULE_V, RULE_V]);
    let a = header.iter().find(|s| s.cols.contains(&2)).unwrap();
    assert_eq!((a.face, a.color), (Face::Bold, text));
    let b = header.iter().find(|s| s.cols.contains(&5)).unwrap();
    assert_eq!(b.face, Face::BoldItalic);

    let rule = table_style("|---|---|", false, text, dim).spans;
    let glyphs: Vec<_> = rule.iter().map(|s| (s.cols.clone(), s.glyph)).collect();
    assert_eq!(
        glyphs,
        [
            (0..1, Some(RULE_LEFT)),
            (1..4, Some(RULE_H)),
            (4..5, Some(RULE_CROSS)),
            (5..8, Some(RULE_H)),
            (8..9, Some(RULE_RIGHT)),
        ]
    );
    assert!(rule.iter().all(|s| s.color == dim));
}

#[test]
fn table_rows_stack_without_gaps_and_scroll_to_the_cursor() {
    let mut doc = Document::new();
    let id = doc.pages()[0].id().clone();
    let page = doc.page_mut(&id).unwrap();
    let wide = format!("| {} |", "x".repeat(40));
    page.insert(&format!("T\nbefore\n{wide}\n{wide}\nafter"));
    page.set_cursor(Cursor { line: 3, col: 40 });
    let m = test_metrics();
    let layout = page_layout(doc.page(&id).unwrap(), 20, &m);
    let [_, before, row1, row2, after] = &layout.lines[..] else {
        unreachable!()
    };
    assert!(row1.top > before.bottom, "a gap before the table");
    assert_eq!(row2.top, row1.bottom, "none between its rows");
    assert!(after.top > row2.bottom);
    assert_eq!(row1.rows.len(), 1, "not wrapped");
    assert!(row1.cut.0 && row1.cut.1);
    assert_eq!(row1.locate(40).1, 18, "the cursor in view");
    assert_eq!(row2.rows, row1.rows, "the table scrolls as one");
}

#[test]
fn a_typed_label_is_in_the_text_color() {
    let (mut doc, root, _) = linked_document(&["first"]);
    let link = doc.links()[0].id;
    doc.set_label(link, "label");
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen::default();
    let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    let rect = screen.labels(&scene, &scene.layout())[0].rect;
    let w = scene.width;
    assert!(any_in(&pixels, w, rect, theme.text.0), "the label");
    assert!(!any_in(&pixels, w, rect, theme.info.0), "no hint");
}

#[test]
fn linked_paragraphs_dash_the_link_color_and_the_selected_one_is_solid_selection() {
    let (mut doc, root, _) = linked_document(&["first", "second", "third"]);
    doc.create_linked_page(&root, 3).unwrap();
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen::default();
    let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    let layout = scene.layout();
    let spans = screen.main_edge_spans(&scene, &layout);
    let kinds: Vec<_> = spans.iter().map(|s| s.kind).collect();
    // Line 3 is linked; line 1, linked too, is the selected one.
    assert_eq!(kinds, [EdgeKind::Linked, EdgeKind::Selected]);
    let bands = screen.bands(&scene, Pane::Primary);
    let third = bands.iter().find(|b| b.line == 3).unwrap();
    assert!(spans[0].top >= third.top && spans[0].bottom <= third.bottom);
    // Down the gutter's left edge: dashes of info (the uncolored
    // link) and border beside the linked paragraph; solid selection
    // beside the selected.
    let x = layout.gutter.x as usize;
    let column = |span: &EdgeSpan| -> Vec<u32> {
        (span.top as usize..span.bottom as usize)
            .map(|y| pixels[y * scene.width as usize + x])
            .collect()
    };
    let linked = column(&spans[0]);
    assert!(linked.contains(&theme.info.0));
    assert!(linked.contains(&theme.border.0));
    assert!(!linked.contains(&theme.selection.0));
    let selected = column(&spans[1]);
    assert!(selected.contains(&theme.selection.0));
    assert!(!selected.contains(&theme.border.0), "solid");
}

#[test]
fn long_labels_wrap_at_thirty_columns() {
    let m = test_metrics();
    let words = TextBuffer::from_text(&"word ".repeat(10));
    let (text, columns) = label_layout(&words, LABEL_MAX_COLUMNS, &m);
    assert_eq!(columns, LABEL_MAX_COLUMNS);
    assert_eq!(text.lines[0].rows.len(), 2);
    let (_, empty) = label_layout(&TextBuffer::new(), LABEL_MAX_COLUMNS, &m);
    assert_eq!(empty, LABEL_MIN_COLUMNS);
    let (_, narrow) = label_layout(&words, 20, &m);
    assert!(narrow <= 20, "a narrow header wraps it sooner");
}

#[test]
fn expanding_keeps_the_main_panel_and_splits_the_gutter() {
    let (mut doc, root, child) = linked_document(&["first", "second"]);
    doc.set_label(doc.links()[0].id, "why");
    let ws = workspace(&doc, &root);
    doc.page_mut(&child).unwrap().set_cursor(Cursor::default());
    let (m, theme) = (test_metrics(), Theme::default());
    let mut scene = scene(&doc, &ws, &m, &theme);
    let expanded = expanded(&doc, &child);
    scene.expanded = Some(&expanded);
    let screen = Screen::default();
    assert_eq!(scene.page_in(Pane::Section).map(Page::id), Some(&child));
    let layout = scene.layout();
    let top = layout.top.unwrap();
    assert_eq!(layout.main.y, top.h, "below the top bar");
    // The label sits in the top bar, over the gutter.
    let labels = screen.labels(&scene, &layout);
    assert_eq!(labels.len(), 1);
    let label = labels[0].rect;
    assert!(top.contains(label.x, label.y));
    let centre = label.x + label.w / 2.0;
    assert!((centre - (layout.gutter.x + layout.gutter.w / 2.0)).abs() <= 1.0);
    // No header: the editor fills the section.
    let section = &screen.sections(&scene, &layout)[0];
    assert_eq!(section.header.h, 0.0);
    // The main panel is still a plain editor.
    let y = top.h + PADDING + TITLE_H + TITLE_GAP + 5.0;
    assert!(matches!(
        screen.hit(&scene, 30.0, y),
        Hit::Text {
            pane: Pane::Primary,
            ..
        }
    ));
    let gutter = layout.gutter;
    assert_eq!(
        screen.hit(&scene, gutter.x + 2.0, y),
        Hit::Band {
            side: Side::Main,
            line: 1
        }
    );
    let frame = screen.frame(&scene, Pane::Section).unwrap();
    assert_eq!(
        screen.hit(&scene, gutter.right() - 2.0, frame.top + 5.0),
        Hit::Band {
            side: Side::Section,
            line: 0
        }
    );
    assert_eq!(
        screen.hit(&scene, frame.x + 1.0, frame.top + 1.0),
        Hit::Text {
            pane: Pane::Section,
            cursor: Cursor { line: 0, col: 0 }
        }
    );
}

#[test]
fn an_expanded_link_has_info_lines_both_sides_and_marks_only_hover() {
    let (doc, root, child) = linked_document(&["first", "second"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    let expanded = expanded(&doc, &child);
    scene.expanded = Some(&expanded);
    scene.focus = Focus::Pane(Pane::Section);
    let mut screen = Screen::default();
    let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    assert!(screen.marks(&scene, &Hit::Nothing).is_empty());
    let layout = scene.layout();
    let (gutter, w) = (layout.gutter, scene.width);
    let inner = gutter_part(gutter, None, &m);
    assert!(!any_in(&pixels, w, inner, theme.selection.0), "no marks");
    let first = screen.bands(&scene, Pane::Primary)[1];
    let spans = screen.main_edge_spans(&scene, &layout);
    assert_eq!(spans.len(), 1);
    assert!(spans[0].top >= first.top && spans[0].bottom <= first.bottom);
    // Tall enough to hold a dash wherever the pattern starts.
    let at = |x: f32, y: f32| Rect {
        x,
        y,
        w: 1.0,
        h: 2.0 * DASH,
    };
    let y = spans[0].top;
    assert!(
        any_in(&pixels, w, at(gutter.x, y), theme.selection.0),
        "main side"
    );
    let top = screen.section_edge_spans(&scene, &layout)[0].top;
    let right = at(gutter.right() - 1.0, top);
    assert!(any_in(&pixels, w, right, theme.info.0), "section side");

    // Hovering a side marks its half, bounded by dashed lines.
    let hover = Hit::Band {
        side: Side::Main,
        line: 2,
    };
    let pixels = render(&scene, &mut fonts, &mut screen, &hover);
    let marks = screen.marks(&scene, &hover);
    assert_eq!(marks.len(), 1);
    let mark = &marks[0];
    let part = |side| gutter_part(gutter, Some(side), &m);
    // The halves meet in the middle, inside the edge strips.
    let edge = gutter_edge(&m);
    let middle = (gutter.x + gutter.w / 2.0).round();
    assert_eq!(part(Side::Main).x, gutter.x + edge);
    assert_eq!(part(Side::Main).right(), middle);
    assert_eq!(part(Side::Section).x, middle);
    assert_eq!(part(Side::Section).right(), gutter.right() - edge);
    let y = mark.top + 2.0;
    assert!(any_in(
        &pixels,
        w,
        at(gutter.x + edge + 1.0, y),
        theme.selection.0
    ));
    // It fills the gutter from its border (the edge strip too), but
    // not the empty scrollbar track beside it.
    let bw = border_width(&m);
    assert!(any_in(
        &pixels,
        w,
        at(gutter.x + bw + 1.0, y),
        theme.selection.0
    ));
    // (Between the dashed lines that cross it.)
    let bar = Rect {
        y: mark.top + bw,
        h: mark.bottom - mark.top - 2.0 * bw,
        ..layout.main_bar
    };
    assert!(!any_in(&pixels, w, bar, theme.selection.0), "no tab");
    // The gutter's border beside the mark is solid selection.
    let border = Rect {
        x: gutter.x,
        y: mark.top + bw,
        w: 1.0,
        h: (2.0 * DASH).min(mark.bottom - mark.top - 2.0 * bw),
    };
    assert!(any_in(&pixels, w, border, theme.selection.0), "selection");
    assert!(!any_in(&pixels, w, border, theme.border.0), "no gaps");
    assert_eq!(
        gutter.w,
        gutter_width(EXPANDED_GUTTER_COLUMNS, &m),
        "five columns while expanded"
    );
    assert!(!any_in(
        &pixels,
        w,
        at(gutter.right() - 2.0, y),
        theme.selection.0
    ));
    // Dashed selection lines bound them instead, out through the
    // gutter.
    let inside = Rect {
        y: mark.top + 2.0,
        h: mark.bottom - mark.top - 4.0,
        ..layout.main
    };
    assert!(!any_in(&pixels, w, inside, theme.selection.0));
    let edge = Rect {
        y: mark.top,
        h: 1.0,
        ..layout.main
    };
    assert!(any_in(&pixels, w, edge, theme.selection.0), "dashed line");
    let across_bar = Rect {
        y: mark.top,
        h: 1.0,
        ..layout.main_bar
    };
    assert!(
        any_in(&pixels, w, across_bar, theme.selection.0),
        "across the scrollbar column"
    );
    assert!(any_in(&pixels, w, layout.top.unwrap(), theme.surface.0));
}

#[test]
fn scrollbars_have_a_bordered_surface_thumb_on_a_background_track() {
    let mut pixels = vec![0; 40 * 40];
    let theme = Theme::default();
    let bar = Scrollbar {
        track: Rect {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 40.0,
        },
        thumb: Rect {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        },
        range: 30.0,
    };
    let at = |x: usize, y: usize| y * 40 + x;
    let mut canvas = Canvas::new(&mut pixels, 40, 40);
    draw_scrollbar(&mut canvas, &theme, &bar, Some(2.0), BorderTheme::Square);
    assert_eq!(pixels[at(5, 5)], theme.surface.0);
    assert_eq!(pixels[at(5, 20)], theme.background.0);
    // A border on the left, top and bottom; the right side is open.
    assert_eq!(pixels[at(0, 5)], theme.border.0);
    assert_eq!(pixels[at(5, 0)], theme.border.0);
    assert_eq!(pixels[at(5, 9)], theme.border.0);
    assert_eq!(pixels[at(9, 5)], theme.surface.0);
}

#[test]
fn hovering_a_side_shows_a_plus_and_the_linked_end_a_minus() {
    let (doc, root, child) = linked_document(&["first", "second"]);
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let mut scene = scene(&doc, &ws, &m, &theme);
    let expanded = expanded(&doc, &child);
    scene.expanded = Some(&expanded);
    let screen = Screen::default();
    let button =
        |scene: &Scene, hover: Hit| screen.marks(scene, &hover).last().and_then(|m| m.button);
    let other = Hit::Band {
        side: Side::Main,
        line: 2,
    };
    assert_eq!(button(&scene, other).map(|b| b.0), Some("+"));
    let linked = Hit::Band {
        side: Side::Main,
        line: 1,
    };
    assert_eq!(button(&scene, linked).map(|b| b.0), Some("-"));
    scene.expanded = None;
    let collapsed = Hit::Band {
        side: Side::Main,
        line: 2,
    };
    assert_eq!(button(&scene, collapsed).map(|b| b.0), Some("+"));
}

#[test]
fn headers_and_the_top_bar_have_a_pin_link_only() {
    let (doc, root, child) = linked_document(&["first"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen::default();
    let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    let header = screen.sections(&scene, &scene.layout())[0].header;
    screen
        .pins
        .retain(|(hit, _)| !matches!(hit, Hit::Stack(..)));
    let (hit, rect) = screen.pins[0].clone();
    assert_eq!(hit, Hit::Pin(0));
    assert!(rect.right() <= header.right() && rect.x > header.x + header.w / 2.0);
    assert!(any_in(&pixels, scene.width, rect, theme.info.0), "drawn");
    let (x, y) = (rect.x + 1.0, rect.y + rect.h / 2.0);
    assert_eq!(screen.hit(&scene, x, y), Hit::Pin(0));
    assert_eq!(
        screen.pins.len(),
        1,
        "no edit link: double-click opens the note"
    );

    let open = |pinned| Expanded {
        pinned,
        ..expanded(&doc, &child)
    };
    let states = [open(false), open(true)];
    let mut widths = Vec::new();
    for expanded in &states {
        scene.expanded = Some(expanded);
        render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
        let top = scene.layout().top.unwrap();
        let n = screen.pins.len();
        let (hit, rect) = screen.pins[n - 1].clone();
        assert_eq!(hit, Hit::TogglePin);
        assert!(top.contains(rect.x, rect.y) && rect.right() <= top.right());
        widths.push(rect.w);
    }
    assert!(widths[1] > widths[0], "pin, then unpin");
}

#[test]
fn a_thumb_near_an_end_of_its_track_is_drawn_reaching_it() {
    let track = Rect {
        x: 0.0,
        y: 30.0,
        w: 14.0,
        h: 400.0,
    };
    let bar = |y: f32| Scrollbar {
        track,
        thumb: Rect {
            y,
            h: 100.0,
            ..track
        },
        range: 300.0,
    };
    assert_eq!(
        bar(32.0).drawn_thumb(8.0),
        Rect {
            h: 102.0,
            ..bar(30.0).thumb
        }
    );
    assert_eq!(
        bar(100.0).drawn_thumb(8.0),
        bar(100.0).thumb,
        "away from the ends"
    );
    let low = bar(325.0).drawn_thumb(8.0);
    assert_eq!((low.y, low.bottom()), (325.0, track.bottom()));
}

#[test]
fn headers_run_across_the_scrollbar_column() {
    let (doc, root, _) = linked_document(&["first"]);
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let scene = scene(&doc, &ws, &m, &theme);
    let screen = Screen::default();
    let layout = scene.layout();
    let header = screen.sections(&scene, &layout)[0].header;
    assert_eq!(header.right(), scene.width);
    let bar = layout.right_bar.unwrap();
    let (x, y) = (bar.x + 2.0, header.y + 2.0);
    assert_eq!(screen.hit(&scene, x, y), Hit::Section(0));
}

#[test]
fn the_info_line_wraps_around_the_main_thumb() {
    let (mut doc, root, child) = linked_document(&["first"]);
    let page = doc.page_mut(&root).unwrap();
    page.set_cursor(Cursor { line: 1, col: 5 });
    page.insert(&"\nmore".repeat(80));
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    let expanded = expanded(&doc, &child);
    scene.expanded = Some(&expanded);
    let mut screen = Screen::default();
    let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    let layout = scene.layout();
    let thumb = screen.scrollbar(&scene, Panel::Main).unwrap().thumb;
    let span = screen.main_edge_spans(&scene, &layout)[0];
    let y = (span.top + span.bottom) / 2.0;
    assert!(thumb.y < y && y < thumb.bottom(), "the thumb is beside it");
    // Tall enough to hold a dash wherever the pattern starts.
    let at = |x: f32| Rect {
        x,
        y: y - DASH,
        w: 1.0,
        h: 2.0 * DASH,
    };
    let w = scene.width;
    assert!(
        any_in(&pixels, w, at(thumb.x), theme.selection.0),
        "around the thumb"
    );
    let gutter = layout.gutter;
    assert!(
        !any_in(&pixels, w, at(gutter.x), theme.selection.0),
        "not between"
    );
    assert!(!any_in(&pixels, w, at(gutter.x), theme.border.0), "no seam");
}

#[test]
fn a_mark_colours_the_thumb_beside_it_and_its_dashed_lines_skip_it() {
    let (mut doc, root, _) = linked_document(&["first"]);
    let page = doc.page_mut(&root).unwrap();
    page.set_cursor(Cursor { line: 1, col: 5 });
    page.insert(&"\nmore".repeat(80));
    page.set_cursor(Cursor { line: 1, col: 0 });
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen::default();
    let hover = Hit::Band {
        side: Side::Main,
        line: 1,
    };
    let pixels = render(&scene, &mut fonts, &mut screen, &hover);
    let layout = scene.layout();
    let marks = screen.marks(&scene, &hover);
    let mark = marks[0];
    let thumb = screen.scrollbar(&scene, Panel::Main).unwrap().thumb;
    let y = (mark.top + mark.bottom) / 2.0;
    assert!(thumb.y < y && y < thumb.bottom(), "the thumb is beside it");
    let w = scene.width;
    let row = |x: f32, y: f32| Rect {
        x,
        y,
        w: 1.0,
        h: 1.0,
    };
    let middle = thumb.x + thumb.w / 2.0;
    assert!(any_in(&pixels, w, row(middle, y), theme.selection.0));
    let gutter = layout.gutter;
    assert!(any_in(
        &pixels,
        w,
        row(gutter.right() - 3.0, y),
        theme.selection.0
    ));
    // The dashed line crosses the editor but not the thumb.
    let line = Rect {
        y: mark.top,
        h: 1.0,
        ..layout.main
    };
    assert!(any_in(&pixels, w, line, theme.selection.0));
    assert!(!any_in(&pixels, w, row(middle, mark.top), theme.border.0));
}

#[test]
fn the_gutter_is_bordered_where_it_meets_the_background() {
    let (mut doc, root, _) = linked_document(&["first"]);
    let page = doc.page_mut(&root).unwrap();
    page.set_cursor(Cursor { line: 1, col: 5 });
    page.insert(&"\nmore".repeat(80));
    page.set_cursor(Cursor { line: 1, col: 0 });
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen::default();
    let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    let layout = scene.layout();
    let gutter = layout.gutter;
    let bw = border_width(&m);
    let thumb = screen.scrollbar(&scene, Panel::Main).unwrap().thumb;
    let left = |y: f32| Rect {
        x: gutter.x,
        y,
        w: bw,
        h: 1.0,
    };
    let w = scene.width;
    assert!(
        !any_in(&pixels, w, left(thumb.y + 5.0), theme.border.0),
        "the thumb joins it"
    );
    assert!(
        any_in(&pixels, w, left(thumb.bottom() + 5.0), theme.border.0),
        "the track does not"
    );
    // The thumb is bordered except on the gutter's side.
    let thumb_left = Rect { w: bw, ..thumb };
    assert!(any_in(&pixels, w, thumb_left, theme.border.0));
    let section = &screen.sections(&scene, &layout)[0];
    let right = |y: f32| Rect {
        x: gutter.right() - bw,
        y,
        w: bw,
        h: 1.0,
    };
    let header = section.header;
    let mid = header.y + header.h / 2.0;
    assert!(
        !any_in(&pixels, w, right(mid), theme.border.0),
        "the header joins it"
    );
    // Below it, beside the section's linked text, the edge is in
    // the link's (uncolored: info) dashes.
    let below = header.bottom() + 5.0;
    let beside = Rect {
        h: 2.0 * DASH,
        ..right(below)
    };
    assert!(any_in(&pixels, w, beside, theme.info.0));
    // The header is bordered above and below.
    let rule = Rect {
        h: bw,
        x: header.x + 20.0,
        w: 10.0,
        ..header
    };
    assert!(any_in(&pixels, w, rule, theme.border.0));
}

#[test]
fn sections_share_the_space_and_short_ones_give_theirs_away() {
    // Room for everything: each gets its natural height.
    assert_eq!(
        fill_heights(&[(10.0, 50.0), (10.0, 80.0)], 300.0),
        [50.0, 80.0]
    );
    // A short one leaves its share to the tall one.
    assert_eq!(
        fill_heights(&[(10.0, 50.0), (10.0, 500.0)], 300.0),
        [50.0, 250.0]
    );
    // Too little room: an even share, never under the least.
    assert_eq!(
        fill_heights(&[(10.0, 400.0), (10.0, 500.0)], 300.0),
        [150.0, 150.0]
    );
    assert_eq!(
        fill_heights(&[(200.0, 400.0), (200.0, 500.0)], 300.0),
        [200.0, 200.0]
    );
}

#[test]
fn a_long_expanded_note_has_its_own_scrollbar() {
    let (mut doc, root, child) = linked_document(&["first"]);
    let long = "\nline".repeat(60);
    doc.page_mut(&child).unwrap().insert(&long);
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let mut scene = scene(&doc, &ws, &m, &theme);
    let expanded = expanded(&doc, &child);
    scene.expanded = Some(&expanded);
    let mut screen = Screen::default();
    let bar = screen.scrollbar(&scene, Panel::Section).expect("a bar");
    let frame = screen.frame(&scene, Pane::Section).unwrap();
    assert_eq!(bar.track.x, scene.layout().right_bar.unwrap().x);
    assert!(bar.track.y >= frame.clip.y && bar.track.bottom() <= frame.clip.bottom());
    let hit = screen.hit(&scene, bar.thumb.x + 1.0, bar.thumb.y + 1.0);
    assert_eq!(hit, Hit::Scrollbar(Panel::Section, BarPart::Thumb));
    screen.set_scroll(&scene, Panel::Section, 1e6);
    assert_eq!(screen.scroll(&scene, Panel::Section), bar.range);
}

#[test]
fn only_the_expanded_label_shows_while_one_is_expanded() {
    let (mut doc, root, _) = linked_document(&["first"]);
    let other = doc.create_linked_page(&root, 1).unwrap();
    doc.page_mut(&other).unwrap().insert("Other");
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let mut scene = scene(&doc, &ws, &m, &theme);
    let screen = Screen::default();
    assert_eq!(screen.labels(&scene, &scene.layout()).len(), 2);
    let link = scene.connections()[1].link;
    let expanded = Expanded {
        page: other,
        link: Some(link),
        main_line: 1,
        line: 0,
        pinned: false,
        stack: Stack::Linked,
    };
    scene.expanded = Some(&expanded);
    let layout = scene.layout();
    let labels = screen.labels(&scene, &layout);
    assert_eq!(labels.len(), 1, "the others' are hidden");
    assert_eq!(
        labels[0].link,
        LinkRef::Doc(link),
        "the expanded one, in the top bar"
    );
    let top = layout.top.unwrap();
    assert!(top.contains(labels[0].rect.x, labels[0].rect.y));
}

#[test]
fn an_expanded_note_stays_open_without_links() {
    let (mut doc, root, child) = linked_document(&["first"]);
    let expanded = expanded(&doc, &child);
    doc.remove_link(expanded.link.unwrap());
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let mut scene = scene(&doc, &ws, &m, &theme);
    scene.expanded = Some(&expanded);
    assert_eq!(scene.page_in(Pane::Section).map(Page::id), Some(&child));
    let shown = scene.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!((shown[0].link.clone(), &shown[0].page), (None, &child));
    let screen = Screen::default();
    let layout = scene.layout();
    assert!(screen.labels(&scene, &layout).is_empty(), "no label");
    assert!(layout.top.is_some(), "the bar stays");
    assert!(screen.marks(&scene, &Hit::Nothing).is_empty());
    assert!(
        screen.section_edge_spans(&scene, &layout).is_empty(),
        "no info line"
    );
}

#[test]
fn the_pending_link_anchor_stays_marked_in_the_gutter() {
    let (doc, root, _) = linked_document(&["first", "second"]);
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let mut scene = scene(&doc, &ws, &m, &theme);
    // While the note to link the cursor's paragraph to is being
    // picked, the paragraph stays marked (see `build_scene`).
    scene.highlight = Some(2);
    let screen = Screen::default();
    let marks = screen.marks(&scene, &Hit::Nothing);
    assert_eq!(marks.len(), 1);
    let band = screen
        .bands(&scene, Pane::Primary)
        .into_iter()
        .find(|b| b.line == 2)
        .expect("the paragraph's band");
    assert_eq!((marks[0].top, marks[0].bottom), (band.top, band.bottom));
    assert!(marks[0].button.is_some(), "the + button stays");
    scene.highlight = None;
    assert!(screen.marks(&scene, &Hit::Nothing).is_empty());
}

#[test]
fn the_main_panel_scrolls_until_its_text_is_gone() {
    let (doc, root, _) = linked_document(&["first"]);
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen::default();
    screen.set_scroll(&scene, Panel::Main, 1e6);
    let height = TITLE_H + TITLE_GAP + 20.0 + PARAGRAPH_GAP;
    assert_eq!(screen.scroll(&scene, Panel::Main), height);
    let bar = screen.scrollbar(&scene, Panel::Main).unwrap();
    assert_eq!(bar.thumb.bottom(), bar.track.bottom());
    assert_eq!(bar.scroll_for(bar.track.y), 0.0);
    let x = bar.track.x + 1.0;
    assert_eq!(
        screen.hit(&scene, x, bar.thumb.y + 1.0),
        Hit::Scrollbar(Panel::Main, BarPart::Thumb)
    );
    assert_eq!(
        screen.hit(&scene, x, bar.track.y + 1.0),
        Hit::Scrollbar(Panel::Main, BarPart::Before)
    );
}

#[test]
fn truncate_adds_ellipsis() {
    assert_eq!(truncate("short", 10), "short");
    assert_eq!(truncate("a long title", 6), "a lon…");
}

#[test]
fn drawing_shows_sections_labels_scrollbars_and_selection() {
    let (mut doc, root, _) = linked_document(&["first", "second"]);
    let page = doc.page_mut(&root).unwrap();
    page.apply(EditCommand::Select(Motion::Right), 90);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let hover = Hit::Band {
        side: Side::Main,
        line: 1,
    };
    let pixels = render(&scene, &mut fonts, &mut Screen::default(), &hover);
    assert!(pixels.contains(&theme.info.0), "the info line and button");
    assert!(pixels.contains(&theme.selection.0), "selection is drawn");
    assert!(pixels.contains(&theme.dim.0), "label boxes, dots");
    assert!(pixels.contains(&theme.selection.0), "the hovered band");
}

#[test]
fn scrollbars_show_only_when_needed() {
    let (doc, root, _) = linked_document(&["first"]);
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen::default();
    assert_eq!(screen.scrollbar(&scene, Panel::Main), None);
    assert_eq!(screen.scrollbar(&scene, Panel::Right), None);
    // A short page still scrolls away; then its bar shows.
    screen.set_scroll(&scene, Panel::Main, 10.0);
    assert!(screen.scrollbar(&scene, Panel::Main).is_some());
}

#[test]
fn the_help_in_an_empty_right_panel_scrolls() {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root\nfirst");
    // Another note, not linked: a right panel with no sections.
    doc.create_page();
    let ws = workspace(&doc, &root);
    let (m, theme) = (test_metrics(), Theme::default());
    let scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen::default();
    let columns = empty_panel_columns(scene.layout().right.unwrap(), &m);
    let rows = empty_panel_rows(columns, true, scene.keys, scene.run_keys);
    assert!(rows.iter().any(|(heading, _)| *heading), "bold headings");
    assert!(rows.len() as f32 * m.line_height > scene.height);
    let bar = screen
        .scrollbar(&scene, Panel::Right)
        .expect("too tall to fit");
    screen.set_scroll(&scene, Panel::Right, 1e6);
    assert_eq!(screen.scroll(&scene, Panel::Right), bar.range, "to the end");
    // Hidden by the setting: the hint and the key for the help,
    // with nothing to scroll.
    let (keys, runs) = (scene.keys, scene.run_keys);
    let hidden = Scene {
        panel_help: false,
        ..scene
    };
    let rows = empty_panel_rows(columns, false, keys, runs);
    assert_eq!(rows.last().unwrap().1, "F1: help");
    assert_eq!(rows.len(), 4);
    let screen = Screen::default();
    assert_eq!(screen.scrollbar(&hidden, Panel::Right), None);
}

#[test]
fn vim_cursors_are_an_inverted_block_and_a_selection_box() {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    let page = doc.page_mut(&root).unwrap();
    page.insert("Root\nmm");
    page.move_to(Cursor { line: 1, col: 0 }, false);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let base = scene(&doc, &ws, &m, &theme);
    let mut pixels = |mode| {
        let scene = Scene {
            vim: Some(mode),
            ..base.clone()
        };
        render(&scene, &mut fonts, &mut Screen::default(), &Hit::Nothing)
    };
    let bar = pixels('I');
    // Where a mode's cursor differs from the bar: its cell.
    let cell = |other: &[u32]| -> Vec<u32> {
        other
            .iter()
            .zip(&bar)
            .filter(|(a, b)| a != b)
            .map(|(a, _)| *a)
            .collect()
    };
    let count =
        |cell: &[u32], color: notegraph_core::Color| cell.iter().filter(|p| **p == color.0).count();
    let normal = cell(&pixels('N'));
    assert!(
        count(&normal, theme.text) > normal.len() / 4,
        "a text block"
    );
    let visual = cell(&pixels('V'));
    assert!(
        count(&visual, theme.selection) > visual.len() / 4,
        "a selection box"
    );
}

#[test]
fn a_hovered_band_shows_a_link_button_in_the_gutter() {
    // A single note: no info lines in the gutter.
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root\nfirst");
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let gutter = scene.layout().gutter;
    let mut info_in_gutter = |hover: &Hit| {
        let pixels = render(&scene, &mut fonts, &mut Screen::default(), hover);
        any_in(&pixels, scene.width, gutter, theme.info.0)
    };
    assert!(!info_in_gutter(&Hit::Nothing));
    assert!(info_in_gutter(&Hit::Band {
        side: Side::Main,
        line: 1
    }));
}

#[test]
fn other_main_paragraphs_can_be_dimmed() {
    let (doc, root, child) = linked_document(&["first"]);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let mut scene = scene(&doc, &ws, &m, &theme);
    // Text-colored pixels in the main panel's title row (the cursor is
    // on paragraph 1).
    let title_in_text_color = |scene: &Scene, fonts: &mut Fonts| {
        let pixels = render(scene, fonts, &mut Screen::default(), &Hit::Nothing);
        let main = scene.layout().main;
        let title = Rect {
            y: PADDING,
            h: m.line_height,
            ..main
        };
        any_in(&pixels, scene.width, title, theme.text.0)
    };
    assert!(title_in_text_color(&scene, &mut fonts));
    scene.dim_others = true;
    assert!(!title_in_text_color(&scene, &mut fonts), "dimmed");
    // Only the focused panel is dimmed: the expanded section, once it
    // is typed in, and not the main note.
    let expanded = expanded(&doc, &child);
    scene.expanded = Some(&expanded);
    let undimmed_while_main_focused = {
        let pixels = render(&scene, &mut fonts, &mut Screen::default(), &Hit::Nothing);
        let mut screen = Screen::default();
        render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
        let clip = screen.frame(&scene, Pane::Section).unwrap().clip;
        let row = screen.bands(&scene, Pane::Section)[0].row;
        let title = Rect {
            y: row,
            h: m.line_height,
            ..clip
        };
        any_in(&pixels, scene.width, title, theme.text.0)
    };
    assert!(
        undimmed_while_main_focused,
        "the unfocused section is not dimmed"
    );
    scene.focus = Focus::Pane(Pane::Section);
    let mut screen = Screen::default();
    let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    let title_of = |pane: Pane| {
        let clip = screen.frame(&scene, pane).unwrap().clip;
        let row = screen.bands(&scene, pane)[0].row;
        Rect {
            y: row,
            h: m.line_height,
            ..clip
        }
    };
    let main_title = title_of(Pane::Primary);
    let undimmed = any_in(&pixels, scene.width, main_title, theme.text.0);
    assert!(undimmed, "main undimmed");
    let title = title_of(Pane::Section);
    assert!(
        !any_in(&pixels, scene.width, title, theme.text.0),
        "section dimmed"
    );
}

#[test]
fn follow_cursor_scrolls_the_focused_page() {
    let lines: Vec<String> = (0..60).map(|i| format!("line {i}")).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (mut doc, root, _) = linked_document(&refs);
    doc.page_mut(&root)
        .unwrap()
        .set_cursor(Cursor { line: 60, col: 0 });
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut screen = Screen {
        follow_cursor: true,
        ..Screen::default()
    };
    render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    assert!(screen.scroll_of(Pane::Primary, &root) > 0.0);
    assert!(!screen.follow_cursor);
    // Centred, as after vim's G: the last line halfway down, the
    // panel scrolled past the end of the text.
    screen.centre_cursor = true;
    render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
    assert!(!screen.centre_cursor);
    let (frame, page, text) = screen.editor(&scene, Pane::Primary).unwrap();
    let area = screen.area(&frame, page, &text);
    let last = &text.lines[60];
    let y = area.row_top(last, 0, &m) + last.metrics(&m).line_height() / 2.0;
    let middle = frame.top + frame.view / 2.0;
    assert!((y - middle).abs() <= 1.0, "{y} {middle}");
}

/// Times a map pan frame on a large document at 2560×1440, for each
/// renderer: what one pointer move costs (pan, hover), and a redraw.
/// Run with `cargo test --release -p notegraph-gui bench_map_pan --
/// --ignored --nocapture`.
#[test]
#[ignore = "a benchmark"]
fn bench_map_pan() {
    use crate::canvas::Recording;
    use notegraph_core::settings::Wallpaper;
    use std::time::Instant;

    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root");
    let sentence = "The quick brown fox jumps over the lazy dog, *again* and **again**. ";
    let mut parent = root.clone();
    for i in 0..80 {
        let page = doc.page_mut(&parent).unwrap();
        for _ in 0..8 {
            page.apply(EditCommand::Newline, 90);
            page.insert(&sentence.repeat(3));
        }
        let line = page.cursor().line;
        let child = doc.create_linked_page(&parent, line).unwrap();
        doc.page_mut(&child).unwrap().insert(&format!("Note {i}"));
        if i % 3 == 0 {
            parent = child;
        }
    }
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    // The same notes again in a linked canvas, beside them.
    let mut copy = notegraph_core::jsoncanvas::Canvas::new(doc.clone());
    copy.document = doc.clone();
    let linked = [crate::graph::LoadedCanvas {
        id: NodeId::from("linked"),
        file: "linked.canvas".into(),
        path: "/linked.canvas".into(),
        wallpaper: Wallpaper::Stipple,
        canvas: copy,
    }];
    let cases = [
        (Wallpaper::Stipple, 0),
        (Wallpaper::Starfield, 0),
        (
            Wallpaper::Solid(notegraph_core::settings::Fill::Named("surface")),
            0,
        ),
        (Wallpaper::Stipple, 1),
    ];
    for (wallpaper, canvases) in cases {
        let scene = Scene {
            width: 2560.0,
            height: 1440.0,
            wallpaper,
            canvases: &linked[..canvases],
            ..scene(&doc, &ws, &m, &theme)
        };
        let (w, h) = (2560, 1440);
        let mut view = GraphView::new(&scene);
        let cache = std::cell::RefCell::new(crate::graph::MapBackdrop::default());
        let editing = Editing {
            backdrop: Some(&cache),
            ..Editing::default()
        };
        let mut pixels = vec![0; w * h];
        let mut recording = Recording::default();
        let frames = std::env::var("BENCH_FRAMES").map_or(30, |f| f.parse().unwrap());
        let (mut moves, mut cpu, mut gpu) = (0.0, 0.0, 0.0);
        // The first frame draws the whole background; later ones only
        // what panning brings into view.
        view.draw(
            &mut Canvas::new(&mut pixels, w, h),
            &mut fonts,
            &scene,
            &editing,
        );
        for frame in 0..frames {
            // A quick pan: 40 pixels a frame is 2400 a second at 60 Hz.
            let step = if frame % 20 < 10 { 40.0 } else { -40.0 };
            let start = Instant::now();
            view.pan(&scene, step, step / 2.0);
            let _ = view.hit(&scene, 500.0, 500.0, None, None);
            moves += start.elapsed().as_secs_f64();
            let start = Instant::now();
            view.draw(
                &mut Canvas::new(&mut pixels, w, h),
                &mut fonts,
                &scene,
                &editing,
            );
            cpu += start.elapsed().as_secs_f64();
            let start = Instant::now();
            view.draw(
                &mut Canvas::record(&mut recording, w, h),
                &mut fonts,
                &scene,
                &editing,
            );
            gpu += start.elapsed().as_secs_f64();
        }
        let ms = |t: f64| t * 1000.0 / frames as f64;
        println!(
            "{wallpaper:?}, {canvases} linked: pointer move {:.2} ms, CPU frame {:.2} ms, GPU recording {:.2} ms ({} ops, atlas {} rows, {} tiles)",
            ms(moves),
            ms(cpu),
            ms(gpu),
            recording.ops.len(),
            recording.atlas_height,
            recording.tiles.len(),
        );
    }
}

/// One step of the zoom-and-pan stress script: what a user flinging
/// the map around does in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum StressStep {
    /// Pan by this many pixels.
    Pan(f32, f32),
    /// Zoom by this factor about this screen point.
    Zoom(f32, (f32, f32)),
}

/// The stress script's step for `frame`, repeating every 160 frames:
/// a quick diagonal pan, zooming in, zooming all the way out (through
/// the overview), a pan in the overview, then zooming back in and
/// panning the other way. The zoom points move about the window so
/// newly shown areas keep changing.
fn stress_step(frame: usize, (w, h): (f32, f32)) -> StressStep {
    let i = frame % 160;
    let point = |k: usize| {
        let k = k as f32;
        (
            w * (0.2 + 0.6 * ((k * 0.37).sin() * 0.5 + 0.5)),
            h * (0.2 + 0.6 * ((k * 0.23).cos() * 0.5 + 0.5)),
        )
    };
    match i {
        0..=29 => StressStep::Pan(60.0, 30.0),
        30..=49 => StressStep::Zoom(1.15, point(i)),
        50..=89 => StressStep::Zoom(1.0 / 1.15, point(i)),
        90..=109 => StressStep::Pan(-80.0, 50.0),
        110..=139 => StressStep::Zoom(1.15, point(i)),
        _ => StressStep::Pan(-60.0, -40.0),
    }
}

/// A map of `notes` notes of a few wrapped paragraphs, linked as a
/// bushy tree, for the stress tests.
fn stress_document(notes: usize) -> (Document, NodeId) {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root");
    let text = "A paragraph of a few words, long enough to wrap once or twice.";
    let mut ids = vec![root.clone()];
    for i in 1..notes {
        let parent = ids[(i - 1) / 3].clone();
        let page = doc.page_mut(&parent).unwrap();
        page.apply(EditCommand::Newline, 90);
        page.insert(text);
        let line = page.paragraphs().count() - 1;
        let child = doc.create_linked_page(&parent, line).unwrap();
        doc.page_mut(&child)
            .unwrap()
            .insert(&format!("Note {i}\n{text}\n{text}"));
        ids.push(child);
    }
    (doc, root)
}

/// Frame times of the stress script over `frames` frames with
/// `wallpaper`, at `size`: (first frame, each later frame, how many
/// frames left background tiles to fill in later).
fn run_stress(
    doc: &Document,
    root: &NodeId,
    wallpaper: notegraph_core::settings::Wallpaper,
    size: (usize, usize),
    frames: usize,
) -> (f64, Vec<f64>, usize) {
    use std::time::Instant;
    let ws = workspace(doc, root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let (w, h) = size;
    let scene = Scene {
        width: w as f32,
        height: h as f32,
        wallpaper,
        ..scene(doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene);
    let cache = std::cell::RefCell::new(crate::graph::MapBackdrop::default());
    let editing = Editing {
        backdrop: Some(&cache),
        ..Editing::default()
    };
    let mut pixels = vec![0; w * h];
    let start = Instant::now();
    view.draw(
        &mut Canvas::new(&mut pixels, w, h),
        &mut fonts,
        &scene,
        &editing,
    );
    let first = start.elapsed().as_secs_f64() * 1000.0;
    let mut times = Vec::with_capacity(frames);
    let mut pending = 0;
    for frame in 0..frames {
        let start = Instant::now();
        match stress_step(frame, (w as f32, h as f32)) {
            StressStep::Pan(dx, dy) => view.pan(&scene, dx, dy),
            StressStep::Zoom(factor, at) => view.zoom_at(&scene, factor, at),
        }
        view.draw(
            &mut Canvas::new(&mut pixels, w, h),
            &mut fonts,
            &scene,
            &editing,
        );
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        pending += usize::from(cache.borrow().pending());
    }
    (first, times, pending)
}

#[test]
fn the_stress_script_zooms_through_the_overview_and_back() {
    let (doc, root) = stress_document(30);
    let ws = workspace(&doc, &root);
    let mut fonts = fonts();
    let m = Metrics::new(&mut fonts, 1.0);
    let theme = Theme::default();
    let scene = Scene {
        width: 800.0,
        height: 600.0,
        ..scene(&doc, &ws, &m, &theme)
    };
    let mut view = GraphView::new(&scene);
    let (mut lowest, mut highest) = (view.zoom, view.zoom);
    for frame in 0..160 {
        match stress_step(frame, (800.0, 600.0)) {
            StressStep::Pan(dx, dy) => view.pan(&scene, dx, dy),
            StressStep::Zoom(factor, at) => view.zoom_at(&scene, factor, at),
        }
        lowest = lowest.min(view.zoom);
        highest = highest.max(view.zoom);
    }
    assert!(
        lowest < crate::graph::FULL_ZOOM,
        "reaches the overview: {lowest}"
    );
    assert!(highest >= 0.99, "and full size: {highest}");
}

#[test]
fn the_stress_script_draws_with_every_kind_of_wallpaper() {
    // A few frames each at a small size: drawing while zooming and
    // panning never panics, whatever the wallpaper.
    let (doc, root) = stress_document(12);
    for wallpaper in notegraph_core::settings::Wallpaper::ALL {
        let (_, times, _) = run_stress(&doc, &root, wallpaper, (320, 240), 8);
        assert_eq!(times.len(), 8);
    }
}

/// Ranks every wallpaper by frame time while the map is zoomed in and
/// out and panned quickly ([`stress_step`]), slowest first. Run with
/// `cargo test --release -p notegraph-gui bench_wallpaper_zoom_pan --
/// --ignored --nocapture`; `BENCH_FRAMES` (default 320) sets the
/// frames each, `BENCH_SIZE` (default 1920x1080) the window, and
/// `BENCH_WALLPAPERS` (comma-separated names) limits the wallpapers.
#[test]
#[ignore = "a benchmark"]
fn bench_wallpaper_zoom_pan() {
    use notegraph_core::settings::Wallpaper;
    let frames = std::env::var("BENCH_FRAMES").map_or(320, |f| f.parse().unwrap());
    let size = std::env::var("BENCH_SIZE").map_or((1920, 1080), |s| {
        let (w, h) = s.split_once('x').expect("BENCH_SIZE is WxH");
        (w.parse().unwrap(), h.parse().unwrap())
    });
    let only = std::env::var("BENCH_WALLPAPERS").ok();
    let (doc, root) = stress_document(120);
    let mut rows = Vec::new();
    // A plain color first, as the baseline every texture adds to.
    let plain = Wallpaper::Solid(notegraph_core::settings::Fill::Named("surface"));
    for wallpaper in std::iter::once(plain).chain(Wallpaper::ALL) {
        let name = wallpaper.name();
        if only
            .as_deref()
            .is_some_and(|only| !only.split(',').any(|n| n.trim() == name))
        {
            continue;
        }
        let (first, mut times, pending) = run_stress(&doc, &root, wallpaper, size, frames);
        let mean_of = |zooming: bool| {
            let picked: Vec<f64> = (0..times.len())
                .filter(|&i| matches!(stress_step(i, (1.0, 1.0)), StressStep::Zoom(..)) == zooming)
                .map(|i| times[i])
                .collect();
            picked.iter().sum::<f64>() / picked.len().max(1) as f64
        };
        let (pan, zoom) = (mean_of(false), mean_of(true));
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        times.sort_by(f64::total_cmp);
        let p95 = times[times.len() * 95 / 100];
        let worst = *times.last().unwrap();
        let slow = times.iter().filter(|t| **t > 16.7).count();
        rows.push((name, first, mean, pan, zoom, p95, worst, slow, pending));
    }
    rows.sort_by(|a, b| b.2.total_cmp(&a.2));
    println!(
        "{} frames each at {}x{}, slowest mean first; over 16.7 ms is a missed 60 Hz frame",
        frames, size.0, size.1
    );
    println!(
        "{:<14} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8}",
        "wallpaper", "first", "mean", "pan", "zoom", "p95", "worst", ">16.7ms", "fill-in"
    );
    for (name, first, mean, pan, zoom, p95, worst, slow, pending) in rows {
        println!(
            "{name:<14} {first:>8.1} {mean:>8.1} {pan:>8.1} {zoom:>8.1} {p95:>8.1} {worst:>8.1} {slow:>8} {pending:>8}"
        );
    }
}

#[test]
fn a_log_or_file_note_leaves_room_below_its_header_for_a_rule() {
    let m = test_metrics();
    for page in [
        Page::new_log(NodeId::from("l"), "L".into()),
        Page::new_file(NodeId::from("f"), "F".into()),
    ] {
        let body = page.body_start();
        assert!(page.buffer().line_count() > body, "it has text below");
        let layout = note_layout(&page, 60, &m, None, None);
        let gap = layout.lines[body].top - layout.lines[body - 1].bottom;
        assert_eq!(gap, m.px(HEADER_GAP));
        // Summaries on the map keep the usual gap.
        let summary = Summary {
            rows: usize::MAX,
            shown: usize::MAX,
            title: 1.0,
            title_rows: None,
        };
        let layout = note_layout(&page, 60, &m, Some(summary), None);
        let gap = layout.lines[body].top - layout.lines[body - 1].bottom;
        assert_eq!(gap, m.px(PARAGRAPH_GAP));
    }
}

#[test]
fn a_note_in_both_stacks_expands_in_the_one_it_was_expanded_from() {
    let (doc, root, child) = linked_document(&["first"]);
    let ws = Workspace::new(
        &doc,
        std::slice::from_ref(&root),
        std::slice::from_ref(&child),
    );
    let (m, theme) = (test_metrics(), Theme::default());
    let mut scene = scene(&doc, &ws, &m, &theme);
    let from_recent = Expanded {
        link: None,
        stack: Stack::Recent,
        ..expanded(&doc, &child)
    };
    scene.expanded = Some(&from_recent);
    assert_eq!(scene.expanded_section(), Some(0));
    let from_linked = expanded(&doc, &child);
    scene.expanded = Some(&from_linked);
    assert_eq!(scene.expanded_section(), Some(1));
    let screen = Screen::default();
    let sections = screen.sections(&scene, &scene.layout());
    let open: Vec<_> = sections.iter().filter(|s| s.expanded).collect();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].shown.stack, Stack::Linked);
}
