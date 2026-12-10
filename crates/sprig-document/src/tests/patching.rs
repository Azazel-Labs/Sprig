use super::*;

#[test]
fn geometry_changes_patch_in_place() {
    let mut rows = String::new();
    for i in 0..20 {
        rows.push_str(&format!(
            r#"<div class="row"><span>row {i}</span><span class="value" id="v{i}">{i}.0</span></div>"#
        ));
    }
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 14px }}
        .row {{ display: flex; justify-content: space-between; padding: 2px; border-bottom: 1px solid #ddd }}
        .value {{ background: #eef; padding: 0 4px }}
        .pad {{ padding: 10px }}
    </style></head><body>{rows}</body></html>"#
    );
    let mut doc = Document::from_html("rows.html", &html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    let value = |d: &Document, i: usize| d.tree().children(d.element_by_id(&format!("v{i}")).unwrap()).next();
    // A live number that gets wider moves its own box and text, and nothing else.
    for (i, t) in [(15, "1234.5"), (15, "7"), (3, "99.99"), (3, "-0.25")] {
        let n = value(&doc, i).unwrap();
        let d = step(&mut doc, |d| _ = d.set_text(n, t));
        assert!(matches!(d, Damage::Paint(_)), "{t}: {d:?}");
    }
    // A row near the bottom that grows pushes down the few after it (the page, shorter than the viewport,
    // keeps its size: a page that changes size is built again).
    let row = doc.tree().node(doc.element_by_id("v17").unwrap()).parent().unwrap();
    let d = step(&mut doc, |d| _ = d.set_class(row, "pad", true));
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    // One near the top moves most of the page, but each row is a group: the rows after it only change the
    // transform they're drawn through, one command each (the first joins the grown row's range across the
    // end of its group).
    let row = doc.tree().node(doc.element_by_id("v1").unwrap()).parent().unwrap();
    let d = step(&mut doc, |d| _ = d.set_class(row, "pad", true));
    let Damage::Paint(ranges) = &d else { panic!("{d:?}") };
    assert_eq!(ranges.len(), 18, "{d:?}");
    assert!(ranges[1..].iter().all(|r| r.len() == 1), "{d:?}");
    let cmds = &doc.current().unwrap().display_list.cmds;
    assert!(
        ranges[1..]
            .iter()
            .all(|r| matches!(cmds[r.start], Cmd::PushTransform(_))),
        "{d:?}"
    );
}

/// A paragraph that draws nothing isn't drawn again when it moves or resizes; one restyled in the same update
/// to draw something is, and one restyled to draw nothing again is left alone after.
#[test]
fn inert_boxes_skip_moves_but_not_restyles() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 12px }
        .card { padding: 4px; border: 1px solid #ccc }
        .on { background: #fdd; border: 1px solid red }
        .hidden { visibility: hidden }
    </style></head><body><div class="card"><p id="p">One</p><p>Two</p></div></body></html>"#;
    let mut doc = Document::from_html("inert.html", html);
    let v = |w| Viewport {
        width: w,
        height: 300.0,
        auto_height: false,
    };
    doc.update(v(400.0));
    let p = doc.element_by_id("p").unwrap();
    let steps = [
        (380.0, None),
        (360.0, Some(("on", true))),
        (340.0, None),
        (330.0, Some(("hidden", true))),
        (320.0, None),
        (310.0, Some(("hidden", false))),
        (300.0, Some(("on", false))),
        (290.0, None),
    ];
    for (w, class) in steps {
        if let Some((class, on)) = class {
            doc.set_class(p, class, on);
        }
        let d = doc.update(v(w));
        let live = doc.current().unwrap().display_list.clone();
        let fresh = doc.frame(v(w)).display_list;
        assert_eq!(live, fresh, "{w}: {d:?}");
        if class.is_none() {
            assert!(matches!(d, Damage::Paint(_)), "{w}: {d:?}");
        }
    }
}

/// Cards that reflow as the window resizes are groups: each one that moves has its transform rewritten, and
/// what's in it (its text, its button) is left as it was.
#[test]
fn resized_cards_move_their_groups() {
    let mut cards = String::new();
    for i in 0..12 {
        cards.push_str(&format!(
            r#"<div class="card"><p>Card {i}</p><p class="n">{i}.5 ms</p><button>Open</button></div>"#
        ));
    }
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 14px }}
        .grid {{ display: flex; flex-wrap: wrap; justify-content: center; gap: 8px }}
        .card {{ width: 150px; padding: 6px; background: #eee; border: 1px solid #ccc; border-radius: 4px }}
        .card p {{ margin: 0 }}
    </style></head><body><div class="grid">{cards}</div></body></html>"#
    );
    let mut doc = Document::from_html("cards.html", &html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    // Centered, the cards move by whole pixels as the width changes by even ones, so only their transforms
    // change; the rows they wrap into change at 700.
    for width in [780.0, 760.0, 700.0, 800.0] {
        let v = Viewport { width, ..viewport() };
        let d = doc.update(v);
        let live = doc.current().unwrap().display_list.clone();
        assert_eq!(live, doc.frame(v).display_list, "at {width}: {d:?}");
        let Damage::Paint(ranges) = &d else {
            panic!("at {width}: {d:?}")
        };
        let changed: Vec<&Cmd> = ranges.iter().flat_map(|r| &live.cmds[r.clone()]).collect();
        assert!(!changed.is_empty(), "at {width}");
        assert!(
            changed.iter().all(|c| matches!(c, Cmd::PushTransform(_))),
            "at {width}: {changed:?}"
        );
    }
}

/// A patch that redraws a run with more glyphs than its room puts them after the list's others, with room to
/// grow, leaving the old ones in no run: when enough are, the list is built again, without them. A run that
/// changes in number inside its room stays where it is.
#[test]
fn patches_leave_few_glyphs_in_no_run() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 10px } p { white-space: nowrap; margin: 0 }
    </style></head><body><p id="t">x</p><p>Still</p></body></html>"#;
    let mut doc = Document::from_html("dead.html", html);
    doc.update(viewport());
    let t = doc.tree().children(doc.element_by_id("t").unwrap()).next().unwrap();
    let (mut patched, mut built) = (0, 0);
    let mut most = 0;
    for i in 0..80 {
        let text = "y".repeat(300 + i % 2);
        match step(&mut doc, |d| _ = d.set_text(t, &text)) {
            Damage::Paint(_) => patched += 1,
            Damage::Full | Damage::Splice(_) => built += 1,
            Damage::None => panic!("{i}: unchanged"),
        }
        most = most.max(doc.current().unwrap().display_list.glyphs.len());
    }
    assert!(patched == 80 && built == 0, "{patched} patched, {built} built");
    assert!(most < 1_000, "{most} glyphs at most");
    // Growing past its room again and again, it leaves enough behind to be built again.
    (patched, built, most) = (0, 0, 0);
    for i in 0..60 {
        let text = "y".repeat(400 + 200 * i);
        match step(&mut doc, |d| _ = d.set_text(t, &text)) {
            Damage::Paint(_) => patched += 1,
            Damage::Full | Damage::Splice(_) => built += 1,
            Damage::None => panic!("{i}: unchanged"),
        }
        most = most.max(doc.current().unwrap().display_list.glyphs.len());
    }
    assert!(patched > 40 && built >= 1, "{patched} patched, {built} built");
    assert!(most < 40_000, "{most} glyphs at most");
}

#[test]
fn live_numbers_match_a_fresh_frame() {
    let mut html = String::from(
        r#"<html><head><style>
        .grid { display: grid; grid-template-columns: repeat(5, 1fr); gap: 2px 8px; padding: 8px }
        .n { text-align: right }
        </style></head><body><div class="grid">"#,
    );
    for i in 0..20 {
        html += &format!(r#"<span class="n">{i}.00</span>"#);
    }
    html += "</div></body></html>";
    let mut doc = Document::from_html("numbers.html", &html);
    doc.update(viewport());
    let span = doc.atoms.get("span").unwrap();
    let texts: Vec<NodeId> = doc
        .tree()
        .descendants(doc.tree().root())
        .filter(|&n| doc.tree().element(n).is_some_and(|e| e.tag == span))
        .map(|n| doc.tree().children(n).next().unwrap())
        .collect();
    // Every number changes every frame; they move nothing, but for the wide one, which widens its column.
    for frame in 1..6 {
        let d = step(&mut doc, |d| {
            for (k, &t) in texts.iter().enumerate() {
                let v = ((k * 7919 + frame * 104_729) % 100_000) as f64 / 100.0;
                let text = if frame == 3 && k == 7 {
                    "a wide 123456789012345678901234567890".to_string()
                } else {
                    format!("{v:.2}")
                };
                d.set_text(t, &text);
            }
        });
        assert!(
            matches!(d, Damage::Paint(_)) || frame == 3 || frame == 4,
            "frame {frame}: {d:?}"
        );
    }
}

#[test]
fn layout_updates_match_a_fresh_frame() {
    // On a page of automatic height, and of a set one, where what only texts move is read out in place.
    for auto_height in [true, false] {
        let mut doc = Document::from_html("layout.html", LAYOUT);
        let mut vp = Viewport {
            auto_height,
            ..viewport()
        };
        doc.update(vp);
        // Each change, updated and checked against a frame from scratch, in order: the kept tree carries
        // every earlier change into the next.
        type Change = Box<dyn Fn(&mut Document)>;
        let class = |el: &'static str, c: &'static str, on: bool| -> Change {
            Box::new(move |d: &mut Document| {
                let n = d.element_by_id(el).unwrap();
                d.set_class(n, c, on);
            })
        };
        let text = |el: &'static str, t: &'static str| -> Change {
            Box::new(move |d: &mut Document| {
                let n = d.tree().children(d.element_by_id(el).unwrap()).next().unwrap();
                d.set_text(n, t);
            })
        };
        let changes: Vec<(&str, Change)> = vec![
            ("bigger inline", class("s", "big", true)),
            ("bigger owner", class("p", "big", true)),
            ("padding", class("row", "pad", true)),
            ("longer text", text("r1", "one, and then some more words")),
            ("shorter text", text("r1", "1")),
            ("text in a span", text("s", "a much longer inline span of text")),
            ("bold flex item", class("r3", "bold", true)),
            ("centered", class("p", "center", true)),
            ("line height", class("p", "tall", true)),
            ("pre", class("p", "pre", true)),
            ("not pre", class("p", "pre", false)),
            ("hidden", class("g2", "gone", true)),
            ("shown", class("g2", "gone", false)),
            (
                "grid item text",
                text("g1", "a cell with text that wraps in its column"),
            ),
            ("display flex", class("p", "flex", true)),
            ("display block", class("p", "flex", false)),
            ("whitespace only", text("r1", "  ")),
            ("text again", text("r1", "back")),
            ("text from nothing", text("d", "now it has text")),
            ("smaller inline", class("s", "big", false)),
            // A button's label, laid out as the button: moved by its alignment, and laid out as a flex item
            // again when its alignment can't be.
            (
                "button label",
                text("btn", "a much longer label for the button, long enough to wrap"),
            ),
            ("button right", class("btn", "right", true)),
            ("button top", class("btn", "top", true)),
            ("button spread", class("btn", "spread", true)),
            ("button unspread", class("btn", "spread", false)),
            ("button column", class("btn", "col", true)),
            ("button row", class("btn", "col", false)),
            ("button short", text("btn", "OK")),
        ];
        let mut patched = 0;
        for (what, change) in changes {
            change(&mut doc);
            patched += matches!(doc.update(vp), Damage::Paint(_)) as u32;
            let live = doc.current().unwrap().display_list.clone();
            // The layout too, read out into the buffers of the one before.
            let live_boxes = doc.dump_json(doc.current().unwrap());
            let fresh = doc.frame(vp);
            assert_eq!(live_boxes, doc.dump_json(&fresh), "after {what} ({auto_height})");
            let fresh = fresh.display_list;
            assert_eq!(live, fresh, "after {what} ({auto_height})");
            // And at another width, without a change.
            vp.width = if vp.width == 800.0 { 333.0 } else { 800.0 };
            doc.update(vp);
            let live = doc.current().unwrap().display_list.clone();
            assert_eq!(
                live,
                doc.frame(vp).display_list,
                "after {what}, resized ({auto_height})"
            );
        }
        // On a page this small most changes move most of it, but text that keeps its line and a flex item that
        // grows are patched.
        assert!(patched >= 4, "{patched} patched");
    }
}

#[test]
fn hovering_every_element_of_the_examples_matches_a_fresh_frame() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        // The stress page's thousands of tiles are all alike, and a fresh frame for each would take minutes.
        if path.extension().is_none_or(|e| e != "html") || path.ends_with("stress.html") {
            continue;
        }
        let mut doc = Document::open(&path).unwrap();
        doc.update(viewport());
        let elements: Vec<NodeId> = doc
            .tree()
            .descendants(doc.tree().root())
            .filter(|&n| doc.tree().element(n).is_some())
            .collect();
        let mut patched = 0;
        for &n in &elements {
            let d = step(&mut doc, |d| d.set_hovered(User::FIRST, Some(n)));
            patched += usize::from(matches!(d, Damage::Paint(_)));
            // And pressing it.
            step(&mut doc, |d| _ = d.set_state(n, ElementState::ACTIVE, true));
            step(&mut doc, |d| _ = d.set_state(n, ElementState::ACTIVE, false));
        }
        assert!(patched > 0, "{}: no hover was a paint-only update", path.display());
    }
}

#[test]
fn hit_testing_finds_the_innermost_box() {
    let mut doc = Document::from_html("live.html", LIVE);
    assert_eq!(doc.hit_test(10.0, 10.0), None);
    doc.update(viewport());
    let p = doc.element_by_id("t").unwrap();
    let r = doc.current().unwrap().layout.box_of(p).unwrap().rect;
    assert_eq!(doc.hit_test(r.x + 1.0, r.y + 1.0), Some(p));
    let a = doc.element_by_id("a").unwrap();
    let ra = doc.current().unwrap().layout.box_of(a).unwrap().rect;
    assert_eq!(doc.hit_test(ra.x + 1.0, ra.y + 1.0), Some(a));
}

#[test]
fn hit_testing_follows_transforms() {
    let mut doc = Document::from_html(
        "t.html",
        r#"<body style="margin: 0"><div id="bar" style="margin: 100px; width: 100px; height: 10px;
            transform: rotate(90deg)"><div id="in" style="width: 10px; height: 10px"></div></div></body>"#,
    );
    doc.update(viewport());
    let bar = doc.element_by_id("bar").unwrap();
    // Laid out across 100..200 at y 100..110, drawn turned about its center (150, 105): down 55..155 at x
    // 145..155.
    assert_ne!(doc.hit_test(190.0, 105.0), Some(bar));
    assert_eq!(doc.hit_test(150.0, 80.0), Some(bar));
    assert_eq!(doc.hit_test(150.0, 150.0), Some(bar));
    // Its child is at its left end, which turned to the top.
    let child = doc.element_by_id("in").unwrap();
    assert_eq!(doc.hit_test(150.0, 60.0), Some(child));
}

#[test]
fn dump_lists_boxes_and_text() {
    let mut doc = Document::from_html("p.html", r#"<body style="margin: 0"><p class="x">Hi</p></body>"#);
    let frame = doc.frame(viewport());
    let text = doc.dump(&frame);
    assert!(text.contains("p.x 0,16 800x"), "{text}");
    assert!(text.contains("\"Hi\""), "{text}");
    assert!(
        doc.dump_json(&frame)
            .contains("\"tag\":\"p\",\"id\":null,\"classes\":[\"x\"]")
    );
}

#[test]
fn svg_roots_are_each_nodes_svg_root() {
    let doc = Document::from_html(
        "svg.html",
        r#"<body><div><p>a</p><svg id="o"><g><svg id="i"><rect/></svg><circle/></g></svg><span>b</span></div>
        <svg id="s"><rect/></svg><p>c</p></body>"#,
    );
    let (tree, atoms) = (&doc.tree, &doc.atoms);
    let svg = atoms.get("svg").unwrap();
    let all: Vec<NodeId> = tree.descendants(tree.root()).collect();
    // In document order, in reverse, every other node, and each alone.
    let mut orders = vec![
        all.clone(),
        all.iter().rev().copied().collect(),
        all.iter().step_by(2).copied().collect(),
    ];
    orders.extend(all.iter().map(|&n| vec![n]));
    let mut path = Vec::new();
    for nodes in orders {
        let mut got = Vec::new();
        svg_roots(tree, svg, &nodes, &mut path, &mut got);
        let want: Vec<NodeId> = nodes.iter().filter_map(|&n| svg_root(tree, atoms, n)).collect();
        assert_eq!(got, want);
    }
}

/// A [`ScaledList`] kept across frames is what scaling each fresh frame gives: patched for a hover, made again
/// for a new scale, and left alone (the clock only) when nothing changed.
#[test]
fn a_scaled_list_follows_the_frames() {
    let html = r#"<html><head><style>
        body { margin: 0 } .b { width: 80px; height: 30px; background: #ccc; border-radius: 6px }
        .b:hover { background: #48f }
    </style></head><body><div class="b" id="b">Hover</div><p>Text under it</p></body></html>"#;
    let mut doc = Document::from_html("scaled.html", html);
    let mut scaled = ScaledList::new();
    let mut step = |doc: &mut Document, scale: f32| -> &'static str {
        let damage = doc.update(viewport());
        let frame = &doc.current().unwrap().display_list;
        let kind = match scaled.update(frame, &damage, scale) {
            ListChange::Time(_) => "time",
            ListChange::Patch(..) => "patch",
            ListChange::Splice(..) => "splice",
            ListChange::Full(_) => "full",
        };
        let (list, s) = scaled.get().unwrap();
        assert_eq!(s, scale);
        assert_eq!(list.cmds, frame.scaled(scale).cmds, "after a {kind}");
        doc.give_back_damage(damage);
        kind
    };
    assert_eq!(step(&mut doc, 1.5), "full");
    assert_eq!(step(&mut doc, 1.5), "time");
    let b = doc.element_by_id("b").unwrap();
    doc.set_hovered(User::FIRST, Some(b));
    assert_eq!(step(&mut doc, 1.5), "patch");
    assert_eq!(step(&mut doc, 2.0), "full");
    doc.set_hovered(User::FIRST, None);
    assert_eq!(step(&mut doc, 2.0), "patch");
}
