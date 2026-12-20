use super::*;
use crate::view::{Focus, Pane};
use notegraph_core::{Document, Workspace};

#[test]
fn a_rounded_note_s_scrollbar_thumb_carries_its_corner() {
    const BG: Rgb = 0xffffff;
    const FRAME: Rgb = 0x000000;
    let note = Rect {
        x: 2.0,
        y: 2.0,
        w: 40.0,
        h: 40.0,
    };
    let (bw, w) = (2.0, 60);
    let draw = |theme, top: f32| {
        let mut pixels = vec![BG; w * w];
        let mut canvas = Canvas::new(&mut pixels, w, w);
        let thumb = Rect {
            x: note.right(),
            y: top,
            w: 10.0,
            h: 16.0,
        };
        draw_jut(&mut canvas, &note, &thumb, (bw, theme), FRAME);
        pixels
    };
    let at = |pixels: &[Rgb], x: f32, y: f32| pixels[y as usize * w + x as usize];
    let right = note.right() + 10.0 - 1.0;
    // At the top: the thumb's outer corner is cut round, the note's
    // corner beside it filled in, so the outline carries on.
    let top = draw(BorderTheme::Rounded, note.y);
    assert_eq!(at(&top, right, note.y), BG, "the thumb's corner is round");
    assert_eq!(at(&top, right - 6.0, note.y), FRAME, "its top edge");
    assert_eq!(at(&top, right, note.y + 8.0), FRAME, "its side");
    assert_eq!(
        at(&top, note.right() - 1.0, note.y),
        FRAME,
        "the note's corner beside it is filled in"
    );
    // Lower down, its bottom corner is round too, and the note's
    // corners are left alone.
    let mid = draw(BorderTheme::Rounded, 14.0);
    assert_eq!(at(&mid, right, 14.0), BG);
    assert_eq!(at(&mid, right, 14.0 + 15.0), BG);
    assert_eq!(at(&mid, note.right() - 1.0, note.y), BG);
    // Where it meets the note's side, the inner corners are filled
    // to an arc: just beside the note, not out at the arc's middle.
    assert_eq!(at(&mid, note.right(), 13.0), FRAME, "above");
    assert_eq!(at(&mid, note.right(), 14.0 + 16.0), FRAME, "below");
    assert_eq!(at(&mid, note.right() + 4.0, 14.0 + 20.0), BG);
    // A square note's thumb stays square.
    let square = draw(BorderTheme::Square, note.y);
    assert_eq!(at(&square, right, note.y), FRAME);
    // A chamfered note's thumb is cut across, its corner beside the
    // note filled in.
    let chamfer = draw(BorderTheme::Chamfer, note.y);
    assert_eq!(at(&chamfer, right, note.y), BG, "the thumb's corner is cut");
    assert_eq!(at(&chamfer, right - 6.0, note.y), FRAME, "past the cut");
    assert_eq!(at(&chamfer, note.right() - 1.0, note.y), FRAME);
    // Within reach of the note's corner, the thumb runs on to the
    // note's top: one corner, not a notch beside the note's.
    let near = draw(BorderTheme::Chamfer, note.y + 3.0);
    assert_eq!(at(&near, right - 6.0, note.y), FRAME, "run on to the top");
    assert_eq!(at(&near, note.right() - 1.0, note.y), FRAME);
    assert_eq!(at(&near, right, note.y), BG, "the one corner is cut");
    // Its corners are no bigger than the thumb has room for: a
    // straight side is left between them, not an arrow's point.
    let mid = draw(BorderTheme::Chamfer, 14.0);
    for y in [20.0, 22.0, 24.0] {
        assert_eq!(at(&mid, right, y), FRAME, "the straight side, row {y}");
    }
}

/// A document whose root links a child, with a short-labelled group
/// round both cells; the group's id and the root's.
fn grouped_document() -> (Document, NodeId, NodeId) {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root\none\ntwo");
    let child = doc.create_linked_page(&root, 1).unwrap();
    doc.page_mut(&child).unwrap().insert("Child\nbody");
    let cells = grid::cells(&doc);
    let (group, _) = grid::add_group(&mut doc, cells[&root], cells[&child]);
    doc.set_group_label(&group, Some("A".into()));
    (doc, group, root)
}

/// A scene of `doc` like the view tests' one: a 1000x600 window.
fn grouped_scene<'a>(
    doc: &'a Document,
    ws: &'a Workspace,
    m: &'a Metrics,
    theme: &'a Theme,
) -> Scene<'a> {
    Scene {
        document: doc,
        theme,
        workspace: ws,
        metrics: m,
        width: 1000.0,
        height: 600.0,
        expanded: None,
        focus: Focus::Pane(Pane::Primary),
        focus_mode: notegraph_core::session::FocusMode::Off,
        highlight: None,
        label_edit: None,
        dim_others: false,
        note_size: (56.0, 80.0),
        panel_help: true,
        keys: Box::leak(Box::default()),
        side_focus: None,
        side_tab: notegraph_core::session::SideTab::Linked,
        side_pins: &[],
        current_file: "test.canvas",
        canvases: &[],
        canvas_slots: &[],
        completion: None,
        current_path: "/test.canvas",
        banner: None,
        link_edges: &[],
        run_keys: &[],
        vim: None,
        wallpaper: Wallpaper::Stipple,
        recolor: None,
        group_background: None,
        pins: &[],
    }
}

#[test]
fn a_group_label_stays_anchored_to_the_top_left_of_its_box_across_pan_and_zoom() {
    let (doc, group, root) = grouped_document();
    let ws = Workspace::new(&doc, std::slice::from_ref(&root), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = grouped_scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let pad = m.px(MAP_LABEL_PAD);
    let zooms = [1.0, 0.7, 0.45, 0.3, 0.25, 0.2, GROUP_OVERVIEW_ZOOM * 0.8];
    for zoom in zooms {
        // The wheel's zoom and the keys' pan, as `app/map_keys.rs`
        // drives them.
        view.zoom_at(&scene, zoom / view.zoom, (500.0, 300.0));
        assert_eq!(view.zoom, zoom);
        for (dx, dy) in [(0.0, 0.0), (173.0, -87.0), (-241.0, 129.0)] {
            view.pan(&scene, dx, dy);
            let origin = view.origin;
            let tags = view.group_tags(&scene, None);
            assert_eq!(tags.len(), 1, "one label at zoom {zoom}");
            let tag = &tags[0];
            assert_eq!(tag.group, group);
            let grect = view
                .groups(&scene)
                .into_iter()
                .find(|(id, _)| *id == group)
                .unwrap()
                .1;
            if view.stage() == Stage::GroupOverview {
                // On the block's upper left edge, outside it.
                assert!(
                    (tag.rect.x - grect.x).abs() <= 1.0,
                    "left aligned at zoom {zoom}, origin {origin:?}"
                );
                assert!(
                    (tag.rect.bottom() - grect.y).abs() <= 1.0,
                    "above the top edge at zoom {zoom}, origin {origin:?}"
                );
            } else {
                // Across the top edge, two paddings in from the left
                // corner, whatever the zoom and wherever the map pans.
                assert!(
                    (tag.rect.x - (grect.x + 2.0 * pad)).abs() <= 1.0,
                    "two paddings in from the left corner at zoom {zoom}, origin {origin:?}"
                );
                assert!(
                    (tag.rect.y + tag.rect.h / 2.0 - grect.y).abs() <= 1.0,
                    "across the top edge at zoom {zoom}, origin {origin:?}"
                );
            }
        }
    }
}

#[test]
fn group_tag_at_finds_the_label_where_group_tags_puts_it() {
    let (doc, group, root) = grouped_document();
    let ws = Workspace::new(&doc, std::slice::from_ref(&root), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = grouped_scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    for zoom in [1.0, 0.45, 0.25, GROUP_OVERVIEW_ZOOM * 0.8] {
        view.zoom = zoom;
        let tag = &view.group_tags(&scene, None)[0];
        // The drawn box hits the group, at the column of the point.
        assert_eq!(
            view.group_tag_at(&scene, None, tag.rect.x + 1.0, tag.rect.y + 1.0),
            Some((group.clone(), 0)),
            "top left of the drawn label at zoom {zoom}"
        );
        let col = 1;
        let x = tag.rect.x + m.px(MAP_LABEL_PAD) + col as f32 * m.info_grid().advance();
        assert_eq!(
            view.group_tag_at(&scene, None, x, tag.rect.y + 1.0),
            Some((group.clone(), col)),
            "column {col} of the drawn label at zoom {zoom}"
        );
    }
}

/// A note as `place_labels` sees one, for label placement tests.
fn bare_node(id: &str, x: f32, y: f32, w: f32, h: f32) -> Node {
    Node {
        page: NodeId::from(id),
        rect: Rect { x, y, w, h },
        text: TextLayout {
            lines: Vec::new(),
            height: 0.0,
        },
        top: 0.0,
        range: 0.0,
    }
}

/// A window big enough that every candidate is inside it.
fn wide_window() -> Rect {
    Rect {
        x: -10000.0,
        y: -10000.0,
        w: 20000.0,
        h: 20000.0,
    }
}

#[test]
fn a_label_out_of_sight_moves_along_its_curve_into_the_window() {
    let m = crate::view::test_metrics();
    let window = Rect {
        x: 0.0,
        y: 0.0,
        w: 400.0,
        h: 300.0,
    };
    let line = |y: f32| [(-800.0, y), (-400.0, y), (300.0, y), (380.0, y)];
    let (a, b) = (line(100.0), line(100.0));
    let labels = place_labels(&[(&a, "because"), (&b, "then")], &[], &m, &window, &[]);
    for label in &labels {
        let r = label.rect;
        assert!(r.x >= 0.0 && r.right() <= 400.0, "in the window: {r:?}");
    }
}

#[test]
fn labels_keep_off_notes_and_each_other_and_place_the_same_every_time() {
    let m = crate::view::test_metrics();
    // A note across the middle of two links' curves.
    let nodes = vec![bare_node("block", 180.0, 90.0, 40.0, 20.0)];
    let line = |y: f32| [(0.0, y), (150.0, y), (250.0, y), (400.0, y)];
    let items = [(&line(100.0), "because"), (&line(120.0), "then")];
    let first = place_labels(&items, &nodes, &m, &wide_window(), &[]);
    let second = place_labels(&items, &nodes, &m, &wide_window(), &[]);
    assert_eq!(first, second, "deterministic across runs");
    let clear = m.px(LABEL_CLEARANCE);
    for label in &first {
        assert!(!label.dimmed, "a free place was found: {:?}", label.rect);
        for n in &nodes {
            let around = Rect {
                x: n.rect.x - clear,
                y: n.rect.y - clear,
                w: n.rect.w + 2.0 * clear,
                h: n.rect.h + 2.0 * clear,
            };
            let o = label.rect.intersect(&around);
            assert!(
                o.is_empty(),
                "off the note: {:?} vs {:?}",
                label.rect,
                n.rect
            );
        }
    }
    let (p, q) = (first[0].rect, first[1].rect);
    let apart = p.right() <= q.x || q.right() <= p.x || p.bottom() <= q.y || q.bottom() <= p.y;
    assert!(apart, "the labels do not intersect: {p:?} {q:?}");
}

#[test]
fn labels_keep_clear_of_group_labels_among_the_taken_rects() {
    let m = crate::view::test_metrics();
    let curve = [(0.0, 100.0), (150.0, 100.0), (250.0, 100.0), (400.0, 100.0)];
    // Group labels' boxes right where the first candidates go.
    let (_, w, h) = label_layout(&curve, "because", &m);
    let clear = m.px(LABEL_CLEARANCE);
    let taken = vec![
        label_candidate(&curve, 0.5, 1.0, w, h, clear, &m),
        label_candidate(&curve, 0.5, -1.0, w, h, clear, &m),
    ];
    let labels = place_labels(&[(&curve, "because")], &[], &m, &wide_window(), &taken);
    assert!(!labels[0].dimmed, "a later candidate was free");
    for t in &taken {
        let o = labels[0].rect.intersect(t);
        assert!(
            o.is_empty(),
            "clear of the group label: {:?} vs {t:?}",
            labels[0].rect
        );
    }
}

#[test]
fn a_label_with_no_free_place_sits_at_the_least_overlapping_candidate_dimmed() {
    let m = crate::view::test_metrics();
    // A note over the whole curve: no candidate is clear of it.
    let nodes = vec![bare_node("wall", -100.0, 0.0, 600.0, 300.0)];
    let curve = [(0.0, 100.0), (150.0, 100.0), (250.0, 100.0), (400.0, 100.0)];
    let items = [(&curve, "because")];
    let first = place_labels(&items, &nodes, &m, &wide_window(), &[]);
    let second = place_labels(&items, &nodes, &m, &wide_window(), &[]);
    assert_eq!(first, second, "deterministic across runs");
    assert!(
        first[0].dimmed,
        "no candidate was free: {:?}",
        first[0].rect
    );
    // The least-overlapping candidate, of all the candidates.
    let (_, w, h) = label_layout(&curve, "because", &m);
    let clear = m.px(LABEL_CLEARANCE);
    let candidates: Vec<Rect> = LABEL_TS
        .iter()
        .enumerate()
        .flat_map(|(i, &t)| {
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            [side, -side].map(|s| label_candidate(&curve, t, s, w, h, clear, &m))
        })
        .collect();
    let best = candidates
        .iter()
        .min_by(|a, b| {
            overlap_with(a, &nodes, &[], clear).total_cmp(&overlap_with(b, &nodes, &[], clear))
        })
        .unwrap();
    assert_eq!(first[0].rect, *best);
}

#[test]
fn the_stage_follows_the_zoom() {
    let view = |zoom| GraphView {
        origin: (0.0, 0.0),
        zoom,
        seed: 0,
        scroll: HashMap::new(),
        selected: Selection::default(),
        focus: None,
        focus_shown: None,
        links_hidden: false,
    };
    assert_eq!(view(1.0).stage(), Stage::Full);
    assert_eq!(view(OVERVIEW_ZOOM).stage(), Stage::Full);
    assert_eq!(view(FULL_ZOOM).stage(), Stage::Full, "contents 15% longer");
    assert_eq!(view(FULL_ZOOM * 0.9).stage(), Stage::Overview);
    assert_eq!(view(OVERVIEW_ZOOM * 0.8).stage(), Stage::Overview);
    assert_eq!(view(GROUP_OVERVIEW_ZOOM).stage(), Stage::Overview);
    assert_eq!(
        view(GROUP_OVERVIEW_ZOOM * 0.8).stage(),
        Stage::GroupOverview
    );
    assert_eq!(view(CANVAS_OVERVIEW_ZOOM).stage(), Stage::GroupOverview);
    assert_eq!(
        view(CANVAS_OVERVIEW_ZOOM * 0.8).stage(),
        Stage::CanvasOverview
    );
}

/// A scene with one note, in a 1000x600 window, as the view tests
/// build one.
fn noted_scene<'a>(
    doc: &'a Document,
    ws: &'a Workspace,
    m: &'a Metrics,
    theme: &'a Theme,
) -> Scene<'a> {
    Scene {
        document: doc,
        theme,
        workspace: ws,
        metrics: m,
        width: 1000.0,
        height: 600.0,
        expanded: None,
        focus: crate::view::Focus::Pane(crate::view::Pane::Primary),
        focus_mode: notegraph_core::session::FocusMode::Off,
        highlight: None,
        label_edit: None,
        dim_others: false,
        note_size: (56.0, 80.0),
        panel_help: true,
        keys: Box::leak(Box::default()),
        side_focus: None,
        side_tab: notegraph_core::session::SideTab::Linked,
        side_pins: &[],
        current_file: "test.canvas",
        canvases: &[],
        canvas_slots: &[],
        completion: None,
        current_path: "/test.canvas",
        banner: None,
        link_edges: &[],
        run_keys: &[],
        vim: None,
        wallpaper: Wallpaper::Stipple,
        recolor: None,
        group_background: None,
        pins: &[],
    }
}

#[test]
fn repeated_zoom_out_at_the_centre_clamps_at_min_zoom_and_crosses_every_stage() {
    let doc = Document::new();
    let root = doc.pages()[0].id().clone();
    let ws = Workspace::new(&doc, std::slice::from_ref(&root), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = noted_scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let centre = (scene.width / 2.0, scene.height / 2.0);
    // Zooming out a step at a time, as the command keys do, from
    // full size: each stage of the map comes, in order.
    let mut stages = vec![view.stage()];
    while view.zoom > min_zoom(&scene) {
        view.zoom_at(&scene, 0.8, centre);
        if view.stage() != *stages.last().unwrap() {
            stages.push(view.stage());
        }
    }
    assert_eq!(
        stages,
        [
            Stage::Full,
            Stage::Overview,
            Stage::GroupOverview,
            Stage::CanvasOverview
        ]
    );
    assert_eq!(view.zoom, min_zoom(&scene), "clamped, not below");
    view.zoom_at(&scene, 0.01, centre);
    assert_eq!(view.zoom, min_zoom(&scene), "still clamped");
}

#[test]
fn zoom_in_at_the_centre_caps_at_full_size_and_keeps_the_centre_fixed() {
    let doc = Document::new();
    let root = doc.pages()[0].id().clone();
    let ws = Workspace::new(&doc, std::slice::from_ref(&root), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = noted_scene(&doc, &ws, &m, &theme);
    let centre = (scene.width / 2.0, scene.height / 2.0);
    let mut view = GraphView::new(&scene);
    // Within one stage the anchor is the centre itself: the canvas
    // point under it stays put, up to the whole-pixel rounding of
    // `keep_in_frame`.
    let origin = view.origin;
    let zoom = view.zoom;
    view.zoom_at(&scene, 0.8, centre);
    let ratio = view.zoom / zoom;
    let expected = (
        centre.0 - (centre.0 - origin.0) * ratio,
        centre.1 - (centre.1 - origin.1) * ratio,
    );
    assert!(
        (view.origin.0 - expected.0).abs() <= 0.5 && (view.origin.1 - expected.1).abs() <= 0.5,
        "the centre stays put: {:?} vs {expected:?}",
        view.origin
    );
    // Zooming in caps at full size.
    view.zoom_at(&scene, 1000.0, centre);
    assert_eq!(view.zoom, 1.0, "capped");
    view.zoom_at(&scene, 1.25, centre);
    assert_eq!(view.zoom, 1.0, "still capped");
}

#[test]
fn each_opening_of_the_map_shows_another_stretch_of_background() {
    let view = |seed| GraphView {
        origin: (0.0, 0.0),
        zoom: 1.0,
        seed,
        scroll: HashMap::new(),
        selected: Selection::default(),
        focus: None,
        focus_shown: None,
        links_hidden: false,
    };
    assert_ne!(fresh_seed(), fresh_seed());
    assert_ne!(view(1).pattern_shift(), view(2).pattern_shift());
    assert_eq!(view(7).pattern_shift(), view(7).pattern_shift());
}

#[test]
fn nearest_picks_the_note_straight_ahead_over_one_off_to_the_side() {
    let node = |id: &str, x: f32, y: f32| Node {
        page: NodeId::from(id),
        rect: Rect {
            x,
            y,
            w: 100.0,
            h: 50.0,
        },
        text: TextLayout {
            lines: Vec::new(),
            height: 0.0,
        },
        top: 0.0,
        range: 0.0,
    };
    let nodes = [
        node("here", 0.0, 0.0),
        node("right", 300.0, 0.0),
        node("near_diagonal", 160.0, 150.0),
        node("below", 0.0, 200.0),
        node("left", -300.0, 20.0),
    ];
    let from = nodes[0].rect;
    let pick = |dir| nearest(&nodes, &from, dir).map(|id| id.to_string());
    assert_eq!(pick(Dir::Right).as_deref(), Some("right"));
    assert_eq!(pick(Dir::Down).as_deref(), Some("below"));
    assert_eq!(pick(Dir::Left).as_deref(), Some("left"));
    assert_eq!(pick(Dir::Up), None);
}

#[test]
fn the_boldest_stipple_layer_is_sparsest_and_the_faintest_densest() {
    let base = STIPPLE_BASE_DENSITY;
    assert_eq!(stipple_density(0, 5), base * 0.25 * 0.75);
    assert_eq!(stipple_density(4, 5), base * 1.5);
    assert!(stipple_density(1, 5) < stipple_density(2, 5));
}

#[test]
fn stipple_layers_draw_dots_then_lines_then_circles_then_both() {
    let marks: Vec<_> = (0..5).map(|l| stipple_mark(l, 5, 0)).collect();
    assert_eq!(
        marks,
        [Mark::Dot, Mark::Dot, Mark::Line, Mark::Circle, Mark::Line]
    );
    assert_eq!(stipple_mark(4, 5, 1), Mark::Circle);
    let m = crate::view::test_metrics();
    let sizes: Vec<_> = [0, 0x80, 0xff].iter().map(|&b| mark_size(b, &m)).collect();
    assert_eq!((sizes[0], sizes[2]), (1, 20));
    assert!(sizes[1] < 10, "mostly small");
}

#[test]
fn stipple_dots_are_one_to_four_pixels() {
    let sizes: std::collections::BTreeSet<_> = (0..10).map(|b| dot_shape(b).len()).collect();
    assert_eq!(sizes.into_iter().collect::<Vec<_>>(), [1, 2, 3, 4]);
}

#[test]
fn a_backdrop_tile_draws_the_light_or_dark_version_asked() {
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let tile = |wallpaper: Wallpaper| {
        let mut pixels = vec![0; 64 * 64];
        let mut canvas = Canvas::new(&mut pixels, 64, 64);
        paint_wallpaper_tile(&mut canvas, wallpaper, (&m, &theme), (0, 0), (0, 0));
        pixels
    };
    let light = tile(Wallpaper::parse("arcs_light").unwrap());
    let dark = tile(Wallpaper::parse("arcs_dark").unwrap());
    assert_ne!(light, dark, "the version reaches the tile");
    assert_eq!(light, tile(Wallpaper::Arcs), "arcs is a light texture");
}

#[test]
fn luminance_runs_from_black_to_white() {
    assert_eq!(luminance(0x000000), 0.0);
    assert!((luminance(0xffffff) - 1.0).abs() < 1e-6);
    assert!(luminance(0xc0392b) < luminance(0xd9d6cc), "red stands out");
}

/// A scene with `document` on an 800x600 window, for map layout
/// tests.
fn test_scene<'a>(
    document: &'a notegraph_core::Document,
    workspace: &'a notegraph_core::Workspace,
    metrics: &'a Metrics,
    theme: &'a Theme,
) -> Scene<'a> {
    Scene {
        document,
        theme,
        workspace,
        metrics,
        focus_mode: notegraph_core::session::FocusMode::Off,
        width: 800.0,
        height: 600.0,
        expanded: None,
        focus: crate::view::Focus::Pane(crate::view::Pane::Primary),
        highlight: None,
        label_edit: None,
        dim_others: false,
        note_size: (40.0, 80.0),
        panel_help: false,
        keys: Box::leak(Box::default()),
        side_focus: None,
        side_tab: notegraph_core::session::SideTab::Linked,
        side_pins: &[],
        vim: None,
        wallpaper: Default::default(),
        recolor: None,
        group_background: None,
        pins: &[],
        run_keys: &[],
        current_file: "test.canvas",
        canvases: &[],
        current_path: "",
        banner: None,
        link_edges: &[],
        canvas_slots: &[],
        completion: None,
    }
}

/// A document of four notes on a grid: "Root" at (0,0), "Alpha" at
/// (0,1), "Beta" at (1,1), "Gamma" far away at (5,5).
fn gridded_document() -> (Document, Vec<NodeId>, NodeId) {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root");
    let alpha = doc.create_page();
    doc.page_mut(&alpha).unwrap().insert("Alpha");
    let beta = doc.create_page();
    doc.page_mut(&beta).unwrap().insert("Beta");
    let gamma = doc.create_page();
    doc.page_mut(&gamma).unwrap().insert("Gamma");
    for (id, col, row) in [(&root, 0, 0), (&alpha, 0, 1), (&beta, 1, 1), (&gamma, 5, 5)] {
        doc.page_mut(id).unwrap().set_cell(Some(Cell { col, row }));
    }
    (doc, vec![root, alpha, beta, gamma.clone()], gamma)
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
        focus_mode: notegraph_core::session::FocusMode::Off,
        highlight: None,
        label_edit: None,
        dim_others: false,
        note_size: (56.0, 80.0),
        panel_help: true,
        keys: Box::leak(Box::default()),
        side_focus: None,
        side_tab: notegraph_core::session::SideTab::Linked,
        side_pins: &[],
        current_file: "test.canvas",
        canvases: &[],
        canvas_slots: &[],
        completion: None,
        current_path: "/test.canvas",
        banner: None,
        link_edges: &[],
        run_keys: &[],
        vim: None,
        wallpaper: notegraph_core::settings::Wallpaper::Stipple,
        recolor: None,
        group_background: None,
        pins: &[],
    }
}

#[test]
fn cell_under_maps_screen_points_to_the_grid_cells_under_them() {
    let mut doc = notegraph_core::Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root");
    doc.page_mut(&root)
        .unwrap()
        .set_cell(Some(Cell { col: 0, row: 0 }));
    let a = doc.create_page();
    doc.page_mut(&a).unwrap().insert("A");
    doc.page_mut(&a)
        .unwrap()
        .set_cell(Some(Cell { col: 2, row: 0 }));
    // A group over column 1, rows 0 to 1: a note placed under a
    // point in its box joins it.
    grid::add_group(&mut doc, Cell { col: 1, row: 0 }, Cell { col: 1, row: 1 });
    let workspace = notegraph_core::Workspace::new(&doc, &[], &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = test_scene(&doc, &workspace, &m, &theme);
    // Window 800 wide, notes 40% of it: 320 units, 560 apart.
    let view = GraphView {
        origin: (0.0, 0.0),
        zoom: 1.0,
        seed: 0,
        scroll: HashMap::new(),
        selected: Default::default(),
        focus: None,
        focus_shown: None,
        links_hidden: false,
    };
    let at = |x: f32, y: f32| view.cell_under(&scene, x, y);
    assert_eq!(at(10.0, 10.0), Cell { col: 0, row: 0 }, "over the root");
    assert_eq!(
        at(439.0, 10.0),
        Cell { col: 0, row: 0 },
        "its band ends at 440"
    );
    assert_eq!(at(441.0, 10.0), Cell { col: 1, row: 0 }, "the gap bisected");
    assert_eq!(
        at(1121.0, 10.0),
        Cell { col: 2, row: 0 },
        "over the other note"
    );
    assert_eq!(
        at(10.0, 200.0),
        Cell { col: 0, row: 1 },
        "empty space below"
    );
    assert_eq!(
        at(441.0, 200.0),
        Cell { col: 1, row: 1 },
        "in the group's box"
    );
    // Panned: the same canvas point under another screen point.
    let view = GraphView {
        origin: (100.0, 50.0),
        ..view
    };
    assert_eq!(
        view.cell_under(&scene, 110.0, 60.0),
        Cell { col: 0, row: 0 }
    );
    // The cell under a point in the group's box is in the group, so
    // a note moved there joins it.
    let cell = view.cell_under(&scene, 541.0, 250.0);
    assert!(doc.groups()[0].contains(cell));
    let new = doc.create_page();
    grid::move_note(&mut doc, &new, cell);
    let group = doc.groups()[0].clone();
    assert!(grid::notes_in_group(&doc, &group).contains(&new));
}

#[test]
fn a_selection_toggles_collapses_and_clears() {
    let mut sel = Selection::default();
    assert!(sel.is_empty());
    sel.toggle(&NodeId::from("a"));
    sel.toggle(&NodeId::from("b"));
    assert_eq!(sel.len(), 2);
    assert!(sel.contains(&NodeId::from("a")));
    sel.toggle(&NodeId::from("a"));
    assert!(!sel.contains(&NodeId::from("a")));
    assert_eq!(sel.len(), 1);
    sel.collapse(NodeId::from("c"));
    assert_eq!(sel.iter().collect::<Vec<_>>(), [&NodeId::from("c")]);
    sel.set([NodeId::from("x"), NodeId::from("x"), NodeId::from("y")]);
    assert_eq!(sel.len(), 2, "repeats drop out");
    sel.remove(&NodeId::from("x"));
    assert_eq!(sel.iter().collect::<Vec<_>>(), [&NodeId::from("y")]);
    sel.clear();
    assert!(sel.is_empty());
}

#[test]
fn a_rubber_band_catches_exactly_the_frames_it_intersects() {
    let node = |id: &str, x: f32, y: f32| Node {
        page: NodeId::from(id),
        rect: Rect {
            x,
            y,
            w: 100.0,
            h: 50.0,
        },
        text: TextLayout {
            lines: Vec::new(),
            height: 0.0,
        },
        top: 0.0,
        range: 0.0,
    };
    let nodes = [
        node("a", 0.0, 0.0),
        node("b", 200.0, 0.0),
        node("c", 0.0, 200.0),
    ];
    let band = Rect {
        x: -10.0,
        y: -10.0,
        w: 150.0,
        h: 100.0,
    };
    assert_eq!(
        notes_within(&nodes, &band),
        [NodeId::from("a")],
        "only the intersecting frame"
    );
    // Touching an edge exactly catches nothing.
    let edge = Rect {
        x: 100.0,
        y: 0.0,
        w: 100.0,
        h: 50.0,
    };
    assert!(notes_within(&nodes, &edge).is_empty());
    let all = Rect {
        x: -100.0,
        y: -100.0,
        w: 1000.0,
        h: 1000.0,
    };
    assert_eq!(notes_within(&nodes, &all).len(), 3);
}

#[test]
fn a_rubber_band_on_the_map_selects_the_notes_it_touches() {
    let (doc, ids, _) = gridded_document();
    let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let nodes = view.nodes(&scene);
    assert_eq!(nodes.len(), 4);
    // A band over the first note's frame alone.
    let rect = nodes[0].rect;
    view.select_within(&scene, &rect);
    assert_eq!(view.selected.iter().collect::<Vec<_>>(), [&nodes[0].page]);
    // A band over everything selects all.
    let all = Rect {
        x: -10_000.0,
        y: -10_000.0,
        w: 20_000.0,
        h: 20_000.0,
    };
    view.select_within(&scene, &all);
    assert_eq!(view.selected.len(), 4);
    // Shift-click toggles one out of, then back into, the selection.
    view.toggle_selected(&ids[1]);
    assert!(!view.selected.contains(&ids[1]));
    view.toggle_selected(&ids[1]);
    assert!(view.selected.contains(&ids[1]));
    view.collapse_selected(ids[2].clone());
    assert_eq!(view.selected.iter().collect::<Vec<_>>(), [&ids[2]]);
}

#[test]
fn a_focused_map_shows_only_the_note_and_the_notes_linked_to_it() {
    use notegraph_core::multicanvas::{LinkEdge, LinkEnd};
    let (mut doc, ids, _) = gridded_document();
    doc.add_link((&ids[0], 0), (&ids[1], 0), "").unwrap();
    let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let before = view.nodes(&scene);
    let pages = |nodes: &[Node]| nodes.iter().map(|n| n.page.clone()).collect::<Vec<_>>();
    view.focus_on(ids[0].clone());
    let after = view.nodes(&scene);
    assert_eq!(pages(&after), [ids[0].clone(), ids[1].clone()]);
    // The notes shown keep their places.
    for node in &after {
        let was = before.iter().find(|n| n.page == node.page).unwrap();
        assert_eq!(node.rect, was.rect);
    }
    // Hidden notes are not hit.
    let hidden = before.iter().find(|n| n.page == ids[2]).unwrap().rect;
    let (cx, cy) = (hidden.x + 1.0, hidden.y + 1.0);
    assert_eq!(view.note_at(&scene, cx, cy), None);
    // A link to another canvas shows its note at this end too.
    let end = |note: &NodeId| LinkEnd {
        file: "/test.canvas".into(),
        note: note.clone(),
        line: 0,
    };
    let edges = [LinkEdge {
        id: "x".into(),
        from: end(&ids[2]),
        to: end(&ids[0]),
        label: String::new(),
    }];
    let crossed = Scene {
        link_edges: &edges,
        ..scene.clone()
    };
    assert_eq!(pages(&view.nodes(&crossed)).len(), 3);
    view.unfocus();
    assert_eq!(view.nodes(&scene).len(), 4);
}

#[test]
fn a_note_with_dimensions_is_drawn_at_its_own_size() {
    let (mut doc, ids, _) = gridded_document();
    doc.page_mut(&ids[0])
        .unwrap()
        .set_dimensions(Some((900, 300)));
    let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let view = GraphView::new(&scene);
    let nodes = view.nodes(&scene);
    let scale = unit(&m) * view.zoom;
    assert_eq!(nodes[0].rect.w, (900.0 * scale).round(), "its own width");
    assert_eq!(nodes[0].rect.h, (300.0 * scale).round(), "its own height");
    assert_eq!(
        nodes[1].rect.w,
        view.node_width(&scene),
        "the others regular"
    );
    // The live preview: the note drawn at the pointer's size.
    let (preview, _) = view.layout_with(&scene, Some((&ids[0], (1200, 400))), None);
    assert_eq!(preview[0].rect.w, (1200.0 * scale).round());
    assert_eq!(preview[0].rect.h, (400.0 * scale).round());
}

#[test]
fn in_the_overview_a_resized_note_keeps_its_size_and_clear_of_the_rest() {
    let (mut doc, ids, _) = gridded_document();
    // Root, at (0,0), resized wider and taller than a regular note;
    // Alpha (0,1) is below it, Beta (1,1) below and right.
    doc.page_mut(&ids[0])
        .unwrap()
        .set_dimensions(Some((900, 800)));
    let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.zoom = 0.3;
    assert_eq!(view.stage(), Stage::Overview);
    let nodes = view.nodes(&scene);
    let node = |id: &NodeId| nodes.iter().find(|n| n.page == *id).unwrap().rect;
    let scale = unit(&m) * view.zoom;
    let (root, alpha, beta) = (node(&ids[0]), node(&ids[1]), node(&ids[2]));
    assert_eq!(root.w, (900.0 * scale).round(), "its own width");
    assert_eq!(root.h, (800.0 * scale).round(), "its own height");
    for other in &nodes[1..] {
        let r = other.rect;
        let apart = r.x >= root.right()
            || r.right() <= root.x
            || r.y >= root.bottom()
            || r.bottom() <= root.y;
        assert!(apart, "{} overlaps the resized note", other.page);
    }
    let gap = |g: i64| (g as f32 * scale).floor();
    assert!(
        beta.x >= root.right() + gap(COLUMN_GAP),
        "its column is as wide"
    );
    assert!(
        alpha.y >= root.bottom() + gap(ROW_GAP),
        "its row is as tall"
    );
    // Pointing at the cells uses the same grid: just right of the
    // resized note is column 1, and its top left is its own.
    let cell = view.cell_under(&scene, root.right() + 2.0, root.y + 2.0);
    assert_eq!(
        cell,
        Cell { col: 0, row: 0 },
        "half a gap is still its band"
    );
    let beyond = view.cell_under(&scene, beta.x + 2.0, root.y + 2.0);
    assert_eq!(beyond, Cell { col: 1, row: 0 });
    assert_eq!(
        view.drop_cell(&scene, &ids[1], (beta.x - alpha.x, 0.0)),
        Some(Cell { col: 1, row: 1 }),
        "dropped on Beta's top left"
    );
    // Each column's and row's box fits the resized note.
    let grid = view.grid(&scene);
    let first = grid.cell_rect(Cell { col: 0, row: 0 });
    assert_eq!((first.width, first.height), (900, 800));
}

#[test]
fn a_dragged_resized_note_highlights_its_own_size() {
    let (mut doc, ids, _) = gridded_document();
    doc.page_mut(&ids[3])
        .unwrap()
        .set_dimensions(Some((900, 800)));
    let landing = GraphView::landing_cells(&doc, &[], &ids[3], Cell { col: 2, row: 0 });
    assert_eq!(landing, vec![(Cell { col: 2, row: 0 }, (900, 800))]);
    // The box inverted is the note's size and half a gap round it,
    // not a regular note's.
    let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.zoom = 0.3;
    // Far from the origin's corner, so the box is not clipped.
    view.origin = (400.0, 400.0);
    let (cw, ch) = (2000, 2000);
    let mut pixels = vec![0u32; cw * ch];
    view.draw_grid_highlight(&mut Canvas::new(&mut pixels, cw, ch), &scene, &landing);
    let scale = unit(&m) * view.zoom;
    let (w, h) = (
        (900.0 * scale).round() as i32 + 2 * (COLUMN_GAP as f32 * scale / 2.0).round() as i32,
        (800.0 * scale).round() as i32 + 2 * (ROW_GAP as f32 * scale / 2.0).round() as i32,
    );
    let lit: Vec<(usize, usize)> = (0..cw * ch)
        .filter(|&i| pixels[i] != 0)
        .map(|i| (i % cw, i / cw))
        .collect();
    let span = |f: fn(&(usize, usize)) -> usize| {
        let v = lit.iter().map(f);
        (v.clone().max().unwrap() - v.min().unwrap() + 1) as i32
    };
    let (iw, ih) = (span(|p| p.0), span(|p| p.1));
    let bw = frame_width(&m).max(1.0) as i32;
    assert_eq!((iw, ih), (w + bw / 2, h + bw / 2));
}

#[test]
fn the_drag_highlight_inverts_the_group_borders_under_it() {
    let (mut doc, ids, _) = gridded_document();
    // A group round Beta's cell, (1,1); Root is dragged onto it.
    grid::add_group(&mut doc, Cell { col: 1, row: 1 }, Cell { col: 1, row: 1 });
    let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.zoom = 0.3;
    view.origin = (40.0, 40.0);
    let nodes = view.nodes(&scene);
    let node = |id: &NodeId| nodes.iter().find(|n| n.page == *id).unwrap().rect;
    let (root, beta) = (node(&ids[0]), node(&ids[2]));
    let offset = (beta.x - root.x, beta.y - root.y);
    let (_, group) = view.groups(&scene)[0];
    let mut fonts = crate::view::Fonts::load("", crate::view::FONT_SIZE).unwrap();
    let (w, h) = (scene.width as usize, scene.height as usize);
    let draw = |moving: Option<(f32, f32)>, fonts: &mut crate::view::Fonts| {
        let mut pixels = vec![0u32; w * h];
        let editing = Editing {
            note: Some(&ids[0]),
            moving,
            ..Editing::default()
        };
        view.draw(&mut Canvas::new(&mut pixels, w, h), fonts, &scene, &editing);
        pixels
    };
    let still = draw(None, &mut fonts);
    let dragged = draw(Some(offset), &mut fonts);
    // A point on the group's left border, halfway down.
    let (x, y) = (group.x as usize, (group.y + group.h / 2.0) as usize);
    let at = |pixels: &[u32]| pixels[y * w + x] & 0x00ff_ffff;
    assert_eq!(at(&still), theme.border.0 & 0x00ff_ffff, "the border");
    assert_eq!(at(&dragged), at(&still) ^ 0x00ff_ffff, "inverted");
}

#[test]
fn a_group_resize_previews_its_box_from_its_corner_to_the_pointer() {
    let mut doc = notegraph_core::Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root");
    doc.page_mut(&root)
        .unwrap()
        .set_cell(Some(Cell { col: 0, row: 0 }));
    let a = doc.create_page();
    doc.page_mut(&a).unwrap().insert("A");
    doc.page_mut(&a)
        .unwrap()
        .set_cell(Some(Cell { col: 2, row: 0 }));
    let (group, _) = grid::add_group(&mut doc, Cell { col: 1, row: 0 }, Cell { col: 1, row: 0 });
    let workspace = notegraph_core::Workspace::new(&doc, &[], &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = test_scene(&doc, &workspace, &m, &theme);
    // Columns 320 wide and 560 apart: column 2's band starts at 1000.
    let view = GraphView {
        origin: (0.0, 0.0),
        zoom: 1.0,
        seed: 0,
        scroll: HashMap::new(),
        selected: Default::default(),
        focus: None,
        focus_shown: None,
        links_hidden: false,
    };
    let at = |x: f32, y: f32| view.group_resize_preview(&scene, &group, x, y);
    assert_eq!(at(1121.0, 10.0), Some(Cell { col: 2, row: 0 }), "over A");
    assert_eq!(
        at(10.0, -500.0),
        Some(Cell { col: 1, row: 0 }),
        "never left of or above its top left cell"
    );
    assert_eq!(
        view.group_resize_preview(&scene, &NodeId::generate(), 10.0, 10.0),
        None
    );
    // The preview draws the box to the pointer's cell, from the same
    // corner; without it the box is as the file has it.
    let (_, still) = view.layout_with(&scene, None, None);
    let (_, grown) = view.layout_with(&scene, None, Some((&group, Cell { col: 2, row: 1 })));
    let (still, grown) = (still[0].1, grown[0].1);
    assert_eq!((grown.x, grown.y), (still.x, still.y));
    assert_eq!(grown.w, still.w + 560.0 * unit(&m), "one more column");
    assert!(grown.h > still.h, "one more row");
}

#[test]
fn the_resize_preview_snaps_to_ten_and_the_regular_size_within_20() {
    let (doc, ids, _) = gridded_document();
    let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let view = GraphView::new(&scene);
    let node = view
        .nodes(&scene)
        .into_iter()
        .find(|n| n.page == ids[0])
        .unwrap();
    let scale = unit(&m) * view.zoom;
    let at = |dx: f32, dy: f32| {
        view.resize_preview(
            &scene,
            &ids[0],
            node.rect.x + dx * scale,
            node.rect.y + dy * scale,
        )
    };
    let (reg_w, reg_h) = regular_note_size(&scene, scene.document.page(&ids[0]).unwrap());
    // A pointer 257 canvas units right and 103 down snaps to 260x100
    // (past the tolerance of the regular size).
    assert_eq!(
        at(257.0, 103.0),
        Some((260.max(reg_w / 2), 100.max(reg_h / 2)))
    );
    // Within 20 of the regular width it snaps to the regular size.
    assert_eq!(at(reg_w as f32 - 20.0, 0.0), Some((reg_w, reg_h / 2)));
    assert_eq!(at(reg_w as f32 + 19.0, 0.0), Some((reg_w, reg_h / 2)));
    // Past the tolerance, the 10 grid; never below half the regular.
    assert_eq!(
        at(reg_w as f32 + 25.0, 0.0).map(|s| s.0),
        Some((reg_w + 30).max(reg_w / 2))
    );
    assert_eq!(
        at(3.0, 3.0),
        Some((reg_w / 2, reg_h / 2)),
        "half the minimum"
    );
}

#[test]
fn select_all_in_group_selects_every_note_seated_in_it() {
    let (mut doc, ids, _) = gridded_document();
    // A group over cells (0,0) to (1,2): Root, Alpha and Beta in it.
    let (group, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 1, row: 2 });
    let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.select_group(&scene, &group);
    let mut selected: Vec<&NodeId> = view.selected.iter().collect();
    selected.sort_by_key(|id| id.as_str().to_owned());
    let mut want: Vec<NodeId> = ids[..3].to_vec();
    want.push(group.clone());
    want.sort_by_key(|id| id.as_str().to_owned());
    assert_eq!(
        selected,
        want.iter().collect::<Vec<_>>(),
        "every note in the group and the group itself, not the one outside"
    );
    // A group id that is not one does nothing.
    let before = view.selected.clone();
    view.select_group(&scene, &ids[3]);
    assert_eq!(view.selected, before);
}

#[test]
fn moving_a_selected_note_moves_the_whole_selection_by_the_same_delta() {
    let (mut doc, ids, _) = gridded_document();
    let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    // Root (0,0), Alpha (0,1) and Beta (1,1) selected; Gamma (5,5) not.
    view.selected
        .set([ids[0].clone(), ids[1].clone(), ids[2].clone()]);
    // Drag Root to (2, 0): every selected note moves by delta (2, 0)
    // relative to Gamma, then the grid is re-zeroed once.
    let shift = view.move_with_selection(&mut doc, &ids[0], Cell { col: 2, row: 0 });
    assert_eq!(shift, Some(Cell { col: -2, row: 0 }));
    let cells = grid::cells(&doc);
    assert_eq!(cells[&ids[0]], Cell { col: 0, row: 0 });
    assert_eq!(cells[&ids[1]], Cell { col: 0, row: 1 });
    assert_eq!(cells[&ids[2]], Cell { col: 1, row: 1 });
    assert_eq!(
        cells[&ids[3]],
        Cell { col: 3, row: 5 },
        "not selected: only the re-zeroing shifts it"
    );
    // A note not in the selection moves alone, swapping with the one there.
    view.selected.collapse(ids[3].clone());
    view.move_with_selection(&mut doc, &ids[3], Cell { col: 0, row: 0 });
    let cells = grid::cells(&doc);
    assert_eq!(cells[&ids[3]], Cell { col: 0, row: 0 });
    assert_eq!(cells[&ids[0]], Cell { col: 3, row: 5 }, "swapped out");
}

#[test]
fn the_drop_highlight_covers_every_selected_notes_landing_cell() {
    let (doc, ids, _) = gridded_document();
    // Root (0,0), Alpha (0,1), Beta (1,1) selected; Gamma (5,5) not.
    let selected = [ids[0].clone(), ids[1].clone(), ids[2].clone()];
    // Dragging Root to (2, 0) lands the selection on (2,0), (2,1), (3,1).
    let landing = GraphView::landing_cells(&doc, &selected, &ids[0], Cell { col: 2, row: 0 });
    let cells: Vec<Cell> = landing.iter().map(|(c, _)| *c).collect();
    assert_eq!(
        cells,
        vec![
            Cell { col: 2, row: 0 },
            Cell { col: 2, row: 1 },
            Cell { col: 3, row: 1 }
        ]
    );
    // A dragged note outside the selection lands alone.
    let cells = GraphView::landing_cells(&doc, &selected, &ids[3], Cell { col: 0, row: 0 });
    assert_eq!(cells, vec![(Cell { col: 0, row: 0 }, (0, 0))]);
}

/// A document of two notes with `n` links between them (one per
/// paragraph pair, each labelled), plus a third note linked to the
/// first one's title: the document, the pair's link ids in document
/// order, the side link, and the two pages.
fn paired_document(n: usize) -> (Document, Vec<LinkId>, LinkId, NodeId, NodeId) {
    let mut doc = Document::new();
    let a = doc.pages()[0].id().clone();
    let body = |prefix: &str| {
        std::iter::once("Title".to_owned())
            .chain((1..=n).map(|i| format!("{prefix}{i}")))
            .collect::<Vec<_>>()
            .join("\n")
    };
    doc.page_mut(&a).unwrap().insert(&body("a"));
    let b = doc.create_page();
    doc.page_mut(&b).unwrap().insert(&body("b"));
    let c = doc.create_page();
    doc.page_mut(&c).unwrap().insert("C");
    let mut links = Vec::new();
    for i in 1..=n {
        links.push(doc.add_link((&a, i), (&b, i), &format!("link{i}")).unwrap());
    }
    let side = doc.add_link((&c, 0), (&a, 0), "side").unwrap();
    (doc, links, side, a, b)
}

#[test]
fn n_links_between_one_pair_share_one_curve_and_keep_n_labels() {
    let (doc, links, side, a, b) = paired_document(3);
    let ws = Workspace::new(&doc, std::slice::from_ref(&a), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let view = GraphView::new(&scene);
    assert_eq!(view.stage(), Stage::Full);
    let nodes = view.nodes(&scene);
    let edges = view.edges(&scene, &nodes, None);
    assert_eq!(edges.len(), 4, "every link keeps its own edge");
    let pairs = pair_curves(&edges);
    assert_eq!(pairs.len(), 2, "one curve per unordered pair of notes");
    let mut want = [a.clone(), b.clone()];
    want.sort();
    let shared = pairs.iter().find(|p| p.pages == want).unwrap();
    assert_eq!(shared.links, links, "the shared curve's links, in order");
    let gap = |p: &[(f32, f32); 4]| (p[3].0 - p[0].0).hypot(p[3].1 - p[0].1);
    let closest = edges
        .iter()
        .filter(|e| links.contains(&e.link))
        .min_by(|x, y| gap(&x.points).total_cmp(&gap(&y.points)))
        .unwrap();
    assert_eq!(
        shared.points, closest.points,
        "the curve between the pair's closest paragraph anchors"
    );
    // A distinct pair still gets a distinct curve of its own.
    let lone = pairs.iter().find(|p| p.links == [side]).unwrap();
    assert_eq!(lone.links.len(), 1);
    assert_ne!(
        lone.points, shared.points,
        "distinct pairs, distinct curves"
    );
    // Every link's label is still placed, on its own curve.
    let labelled: Vec<&Edge> = edges.iter().filter(|e| !e.label.is_empty()).collect();
    let labels = place_labels(&curves(&labelled), &nodes, &m, &scene.window(), &[]);
    assert_eq!(labels.len(), labelled.len());
    let pair_labels = labelled
        .iter()
        .zip(&labels)
        .filter(|(e, _)| links.contains(&e.link))
        .count();
    assert_eq!(pair_labels, 3, "N links on one pair still get N labels");
}

#[test]
fn a_click_on_a_shared_curve_lands_on_all_its_links() {
    let (doc, links, _side, a, _b) = paired_document(3);
    let ws = Workspace::new(&doc, std::slice::from_ref(&a), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let view = GraphView::new(&scene);
    let nodes = view.nodes(&scene);
    let edges = view.edges(&scene, &nodes, None);
    let shared = pair_curves(&edges)
        .into_iter()
        .find(|p| p.links == links)
        .unwrap();
    let mut found = None;
    for i in 1..CURVE_STEPS {
        let t = i as f32 / CURVE_STEPS as f32;
        let (x, y) = bezier_at(&shared.points, t);
        if let MapHit::Curve(got) = view.hit(&scene, x, y, None, None) {
            found = Some(got);
            break;
        }
    }
    assert_eq!(found, Some(links), "the shared curve carries its links");
    // Far from every curve, a click lands on nothing.
    let (x, y) = bezier_at(&shared.points, 0.5);
    assert_eq!(view.hit(&scene, x + 5000.0, y, None, None), MapHit::Nothing);
}

#[test]
fn a_click_on_a_shared_curve_cycles_through_its_links() {
    let (_doc, links, side, _a, _b) = paired_document(3);
    assert_eq!(cycle_link(&links, None), links[0], "none edited: the first");
    assert_eq!(cycle_link(&links, Some(&LinkRef::Doc(links[0]))), links[1]);
    assert_eq!(cycle_link(&links, Some(&LinkRef::Doc(links[1]))), links[2]);
    assert_eq!(
        cycle_link(&links, Some(&LinkRef::Doc(links[2]))),
        links[0],
        "wraps round"
    );
    assert_eq!(
        cycle_link(&links, Some(&LinkRef::Doc(side))),
        links[0],
        "a link outside the pair restarts"
    );
    assert_eq!(
        cycle_link(&links, Some(&LinkRef::Edge("edge".into()))),
        links[0],
        "an inter-canvas link restarts"
    );
}

#[test]
fn a_selection_dragged_from_a_linked_canvas_highlights_every_landing_cell() {
    // The selection lives in the linked canvas; the open file has only
    // its own, unrelated note.
    let (linked, ids, _) = gridded_document();
    let mut canvas = notegraph_core::jsoncanvas::Canvas::default();
    canvas.document = linked;
    let here = Document::new();
    let others = [LoadedCanvas {
        id: NodeId::from("c1"),
        file: "other.canvas".into(),
        path: "/notes/other.canvas".into(),
        wallpaper: notegraph_core::settings::Wallpaper::Stipple,
        canvas,
    }];
    let ws = Workspace::new(&here, &[], &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let mut scene = scene(&here, &ws, &m, &theme);
    scene.canvases = &others;
    let view = GraphView::new(&scene);
    let selected = [ids[0].clone(), ids[1].clone(), ids[2].clone()];
    let editing = Editing {
        note: Some(&ids[0]),
        selected: &selected,
        canvas: Some(&others[0].id),
        moving: Some((0.0, 0.0)),
        ..Editing::default()
    };
    let open_file = NodeId::from("");
    let drop = Some((open_file.clone(), Cell { col: 2, row: 0 }));
    // Root, Alpha and Beta land together in the open file, as they would
    // on their own canvas.
    let cells: Vec<Cell> = view
        .drop_cells(&scene, &editing, &drop, &open_file)
        .iter()
        .map(|(c, _)| *c)
        .collect();
    assert_eq!(
        cells,
        vec![
            Cell { col: 2, row: 0 },
            Cell { col: 2, row: 1 },
            Cell { col: 3, row: 1 }
        ]
    );
    // The linked canvas, not dropped on, shows none.
    assert!(view
        .drop_cells(&scene, &editing, &drop, &others[0].id)
        .is_empty());
}

#[test]
fn links_are_drawn_at_the_border_width_and_frames_at_twice_it() {
    let m = crate::view::test_metrics();
    assert_eq!(link_width(&m), crate::view::border_width(&m));
    assert_eq!(frame_width(&m), 2.0 * link_width(&m));
}

/// A root note linking five others, laid out across the map.
fn row_document() -> Document {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    doc.page_mut(&root).unwrap().insert("Root\na\nb\nc\nd\ne");
    for line in 1..=5 {
        let child = doc.create_linked_page(&root, line).unwrap();
        doc.page_mut(&child).unwrap().insert("Child\nbody");
    }
    doc
}

#[test]
fn changing_the_note_width_keeps_the_middle_note_in_the_middle() {
    let doc = row_document();
    let root = doc.pages()[0].id().clone();
    let ws = Workspace::new(&doc, std::slice::from_ref(&root), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let narrow = Scene {
        note_size: (20.0, 80.0),
        ..noted_scene(&doc, &ws, &m, &theme)
    };
    let wide = Scene {
        note_size: (50.0, 80.0),
        ..narrow.clone()
    };
    let centre = (narrow.width / 2.0, narrow.height / 2.0);
    let mut view = GraphView::new(&narrow);
    // Look at a note off to the side of the root, so widening moves it.
    let far = view
        .nodes(&narrow)
        .into_iter()
        .max_by(|a, b| a.rect.x.total_cmp(&b.rect.x))
        .unwrap()
        .page;
    view.centre_on(&narrow, &far);
    let start = view.origin;
    let at = |view: &GraphView, scene: &Scene| {
        let node = view.nodes(scene).into_iter().find(|n| n.page == far);
        node.unwrap().rect
    };
    let before = at(&view, &narrow);
    assert!(before.contains(centre.0, centre.1));
    // Unfollowed, the wider notes push it away from the middle.
    assert!(!at(&view, &wide).contains(centre.0, centre.1));
    view.follow_layout(&narrow, &wide);
    let after = at(&view, &wide);
    assert!(after.contains(centre.0, centre.1), "{after:?}");
    // At the same share of its width and height.
    let share = |r: Rect| ((centre.0 - r.x) / r.w, (centre.1 - r.y) / r.h);
    let (b, a) = (share(before), share(after));
    assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
    // Going back brings the view back.
    view.follow_layout(&wide, &narrow);
    assert!((view.origin.0 - start.0).abs() <= 1.0);
    assert!((view.origin.1 - start.1).abs() <= 1.0);
}

#[test]
fn resizing_the_window_keeps_the_middle_note_in_the_middle() {
    let doc = row_document();
    let root = doc.pages()[0].id().clone();
    let ws = Workspace::new(&doc, std::slice::from_ref(&root), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let small = noted_scene(&doc, &ws, &m, &theme);
    let big = Scene {
        width: 1600.0,
        height: 900.0,
        ..small.clone()
    };
    let mut view = GraphView::new(&small);
    let share = |view: &GraphView, scene: &Scene| {
        let node = view.nodes(scene).into_iter().find(|n| n.page == root);
        let r = node.unwrap().rect;
        let (x, y) = (scene.width / 2.0, scene.height / 2.0);
        ((x - r.x) / r.w, (y - r.y) / r.h)
    };
    let before = share(&view, &small);
    view.follow_layout(&small, &big);
    let after = share(&view, &big);
    assert!((after.0 - before.0).abs() < 0.01, "{before:?} {after:?}");
    assert!((after.1 - before.1).abs() < 0.01, "{before:?} {after:?}");
}

#[test]
fn a_point_beyond_a_note_keeps_its_distance_from_the_edge() {
    let share = Share::of(130.0, 0.0, 100.0);
    assert_eq!(share.share, 1.0);
    assert_eq!(share.on(50.0, 200.0), 280.0);
    let inside = Share::of(25.0, 0.0, 100.0);
    assert_eq!(inside.on(0.0, 200.0), 50.0);
}

#[test]
fn hidden_links_leave_only_the_selected_notes() {
    let (doc, links, side, a, b) = paired_document(2);
    let ws = Workspace::new(&doc, std::slice::from_ref(&a), &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    let nodes = view.nodes(&scene);
    let ids = |edges: Vec<Edge>| edges.into_iter().map(|e| e.link).collect::<Vec<_>>();
    assert_eq!(ids(view.edges(&scene, &nodes, None)).len(), 3);
    view.links_hidden = true;
    assert!(view.edges(&scene, &nodes, None).is_empty(), "none selected");
    assert_eq!(ids(view.edges(&scene, &nodes, Some(&b))), links);
    let mut all = links.clone();
    all.push(side);
    assert_eq!(ids(view.edges(&scene, &nodes, Some(&a))), all);
}

/// Notes on the cells given, each titled by its cell and holding
/// `paragraphs` paragraphs, so rows are as tall as their tallest note
/// at full size, but all alike in the overview.
fn uneven_document(cells: &[(i64, i64, usize)]) -> Document {
    let mut doc = Document::new();
    let mut ids = vec![doc.pages()[0].id().clone()];
    while ids.len() < cells.len() {
        ids.push(doc.create_page());
    }
    for (id, &(col, row, paragraphs)) in ids.iter().zip(cells) {
        let body = "some words in a paragraph\n".repeat(paragraphs);
        let page = doc.page_mut(id).unwrap();
        page.insert(&format!("Note {col}{row}\n{body}"));
        page.set_cell(Some(Cell { col, row }));
    }
    doc
}

/// Each title in view, by note, after `view` zooms by `factor` about
/// `at`, against where scaling about `at` alone takes it from before.
fn title_shifts(
    view: &mut GraphView,
    scene: &Scene,
    factor: f32,
    at: (f32, f32),
) -> Vec<(NodeId, f32, f32)> {
    let before = view.titles_in_view(scene);
    let zoom = view.zoom;
    view.zoom_at(scene, factor, at);
    let ratio = view.zoom / zoom;
    let after: HashMap<_, _> = view.titles_in_view(scene).into_iter().collect();
    before
        .into_iter()
        .filter_map(|(page, (x, y))| {
            let (nx, ny) = after.get(&page)?;
            let dx = nx - (at.0 + (x - at.0) * ratio);
            let dy = ny - (at.1 + (y - at.1) * ratio);
            Some((page, dx, dy))
        })
        .collect()
}

#[test]
fn crossing_into_and_out_of_the_overview_keeps_a_row_s_titles_in_place() {
    // One row of notes of different lengths: in both stages their
    // titles share a line, so one pan keeps every one in place.
    let doc = uneven_document(&[(0, 0, 0), (1, 0, 6), (2, 0, 2)]);
    let ws = Workspace::new(&doc, &[], &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.zoom = FULL_ZOOM * 0.9;
    view.origin = (60.0, 200.0);
    assert_eq!(view.stage(), Stage::Overview);
    let at = (700.0, 420.0);
    let factor = 1.0 / 0.9 * 1.05;
    let shifts = title_shifts(&mut view, &scene, factor, at);
    assert_eq!(view.stage(), Stage::Full);
    assert_eq!(shifts.len(), 3, "every title stays in view: {shifts:?}");
    for (page, dx, dy) in &shifts {
        assert!(
            dx.abs() <= 2.0 && dy.abs() <= 2.0,
            "{page:?} moved {dx}, {dy}"
        );
    }
    // And back out again.
    let shifts = title_shifts(&mut view, &scene, 1.0 / factor, at);
    assert_eq!(view.stage(), Stage::Overview);
    assert_eq!(shifts.len(), 3);
    for (page, dx, dy) in &shifts {
        assert!(
            dx.abs() <= 2.0 && dy.abs() <= 2.0,
            "{page:?} moved {dx}, {dy}"
        );
    }
}

#[test]
fn crossing_into_full_size_keeps_the_note_under_the_pointer_in_place() {
    // A column of tall notes above a row of others, as a map with
    // groups of each: at full size the rows grow far apart, but the note
    // under the pointer keeps its title where it was, the others making
    // way, and zooming back out returns to where it started.
    let doc = uneven_document(&[
        (0, 0, 8),
        (0, 1, 6),
        (0, 2, 7),
        (0, 4, 5),
        (1, 4, 9),
        (2, 4, 4),
        (3, 4, 6),
    ]);
    let ws = Workspace::new(&doc, &[], &[]);
    let m = crate::view::test_metrics();
    let theme = Theme::default();
    let scene = scene(&doc, &ws, &m, &theme);
    let mut view = GraphView::new(&scene);
    view.zoom = FULL_ZOOM * 0.9;
    view.origin = (60.0, 20.0);
    let start = view.clone();
    for pointed in ["Note 24", "Note 00"] {
        let mut view = start.clone();
        let (page, title) = view
            .titles_in_view(&scene)
            .into_iter()
            .find(|(page, _)| doc.page(page).unwrap().title() == pointed)
            .unwrap();
        // The pointer a little below and right of the title.
        let at = (title.0 + 30.0, title.1 + 8.0);
        let factor = 1.0 / 0.9 * 1.05;
        let shifts = title_shifts(&mut view, &scene, factor, at);
        assert_eq!(view.stage(), Stage::Full);
        let (_, dx, dy) = shifts.iter().find(|(p, ..)| *p == page).unwrap();
        assert!(
            dx.abs() <= 2.0 && dy.abs() <= 2.0,
            "{pointed}'s title moved {dx}, {dy}"
        );
        view.zoom_at(&scene, 1.0 / factor, at);
        assert!(
            (view.origin.0 - start.origin.0).abs() <= 1.0
                && (view.origin.1 - start.origin.1).abs() <= 1.0,
            "back where it started: {:?} vs {:?}",
            view.origin,
            start.origin
        );
    }
}
