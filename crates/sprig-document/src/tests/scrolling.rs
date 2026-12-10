use super::*;

#[test]
fn scrolling_rewrites_one_transform() {
    let mut rows = String::new();
    for i in 0..50 {
        rows.push_str(&format!(r#"<div class="row" id="r{i}">Row {i}</div>"#));
    }
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 14px }}
        .list {{ height: 100px; overflow-y: scroll; padding: 4px; border: 2px solid #ccc }}
        .row {{ height: 20px; border-bottom: 1px solid #ddd; background: white }}
        .row:hover {{ background: #eef }}
        .tall {{ height: 40px }}
        .gone {{ display: none }}
    </style></head><body><div class="list" id="list">{rows}</div><p id="after">After</p></body></html>"#
    );
    let mut doc = Document::from_html("scroll.html", &html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    let list = doc.element_by_id("list").unwrap();
    // 50 rows of 21 pixels between the padding, in a padding box 108 pixels tall.
    assert_eq!(doc.scroll_range(list), Some((0.0, 4.0 + 50.0 * 21.0 + 4.0 - 108.0)));
    assert_eq!(doc.scroll_range(doc.element_by_id("after").unwrap()), None);
    // Scrolling within the rows drawn rewrites the one transform they're drawn through, and the thumb.
    for dy in [10.0, 12.0, -15.0] {
        let d = step(&mut doc, |d| assert!(d.scroll_by(list, (0.0, dy))));
        assert!(
            matches!(d, Damage::Paint(ref r) if r.len() == 2 && r.iter().all(|r| r.len() == 1)),
            "{dy}: {d:?}"
        );
    }
    // Rows far from the box aren't drawn, so scrolling far draws the rows near it, as a fresh frame does.
    let drawn = |doc: &Document| {
        let cmds = &doc.current().unwrap().display_list.cmds;
        cmds.iter().filter(|c| matches!(c, Cmd::Glyphs { .. })).count()
    };
    assert!(drawn(&doc) < 40, "{} rows drawn", drawn(&doc));
    let d = step(&mut doc, |d| assert!(d.scroll_by(list, (0.0, 400.0))));
    assert!(matches!(d, Damage::Splice(_)), "{d:?}");
    assert_eq!(doc.scroll_offset(list), (0.0, 407.0));
    // It stops at either end, and sideways it doesn't scroll at all.
    assert!(doc.scroll_by(list, (0.0, 10_000.0)));
    assert!(!doc.scroll_by(list, (0.0, 10.0)));
    assert!(!doc.scroll_by(list, (25.0, 0.0)));
    step(&mut doc, |_| {});
    assert_eq!(doc.scroll_offset(list), (0.0, 950.0));
    // What's hit is the row scrolled under the point, never one scrolled out of the box.
    let box_top = 2.0 + 4.0;
    let row = |doc: &Document, i: usize| doc.element_by_id(&format!("r{i}"));
    assert_eq!(doc.hit_test(50.0, box_top + 1.0), row(&doc, 45));
    assert_eq!(doc.hit_test(50.0, 130.0), doc.element_by_id("after"));
    // The wheel scrolls the list while it can, and passes on what it can't.
    assert_eq!(doc.scroller_at(50.0, 50.0, (0.0, 10.0)), None);
    assert_eq!(doc.scroller_at(50.0, 50.0, (0.0, -10.0)), Some(list));
    assert_eq!(doc.scroller_at(50.0, 150.0, (0.0, -10.0)), None);
    // Scrolled with other changes, the rows repaint with it in place.
    let r45 = row(&doc, 45).unwrap();
    let d = step(&mut doc, |d| {
        d.set_hovered(User::FIRST, Some(r45));
        d.scroll_by(list, (0.0, -21.0));
    });
    assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    // A row that grows keeps the list where it was scrolled.
    let r3 = row(&doc, 3).unwrap();
    step(&mut doc, |d| _ = d.set_class(r3, "tall", true));
    assert_eq!(doc.scroll_offset(list), (0.0, 929.0));
    assert!(doc.scroll_by(list, (0.0, 10_000.0)));
    step(&mut doc, |_| {});
    assert_eq!(doc.scroll_offset(list), (0.0, 970.0));
    // Content that shrinks scrolls back with it.
    step(&mut doc, |d| _ = d.set_class(r3, "tall", false));
    assert_eq!(doc.scroll_offset(list), (0.0, 950.0));
    step(&mut doc, |d| {
        for i in 0..45 {
            let r = row(d, i).unwrap();
            d.set_class(r, "gone", true);
        }
    });
    assert_eq!(doc.scroll_range(list), Some((0.0, 4.0 + 5.0 * 21.0 + 4.0 - 108.0)));
    assert_eq!(doc.scroll_offset(list), (0.0, 5.0));
    // The range kept from clamping is the new layout's.
    assert!(!doc.scroll_by(list, (0.0, 10_000.0)));
    assert!(doc.scroll_by(list, (0.0, -1.0)));
    step(&mut doc, |_| {});
    assert_eq!(doc.scroll_offset(list), (0.0, 4.0));
    // Content that fits leaves it unscrolled.
    step(&mut doc, |d| _ = d.set_class(row(d, 45).unwrap(), "gone", true));
    assert_eq!(doc.scroll_offset(list), (0.0, 0.0));
}

/// A scroll container draws only the children near its box, and every change that moves one across that
/// edge, scrolls it, or reaches further draws as a fresh frame does; a child far away that draws into it (a
/// shadow, a transform) is drawn.
#[test]
fn far_children_of_scrollers_match_fresh_frames() {
    let mut rows = String::new();
    for i in 0..80 {
        rows.push_str(&format!(r#"<div class="row" id="r{i}">Row {i}</div>"#));
    }
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 14px }}
        .list {{ height: 100px; overflow-y: scroll; padding: 4px }}
        .row {{ height: 20px; border-bottom: 1px solid #ddd; background: white }}
        .hot {{ background: #fee }}
        .push {{ margin-top: 300px }}
        .far {{ box-shadow: 0 -1400px 4px #000 }}
        .near {{ box-shadow: 0 -400px 4px #000 }}
        .moved {{ transform: translate(0px, -1400px) }}
    </style></head><body><div class="list" id="list">{rows}</div></body></html>"#
    );
    let mut doc = Document::from_html("far.html", &html);
    doc.update(viewport());
    let list = doc.element_by_id("list").unwrap();
    let row = |doc: &Document, i: usize| doc.element_by_id(&format!("r{i}")).unwrap();
    let class = |i: usize, c: &'static str, on: bool| move |d: &mut Document| _ = d.set_class(row(d, i), c, on);
    // A row in view repaints in place.
    assert!(matches!(step(&mut doc, class(2, "hot", true)), Damage::Paint(_)));
    // Rows pushed out of what's drawn, and back.
    step(&mut doc, class(10, "push", true));
    step(&mut doc, class(10, "push", false));
    // A far row whose shadow or transform reaches back into view is drawn.
    for c in ["far", "moved"] {
        step(&mut doc, class(70, c, true));
        let cmds = doc.current().unwrap().display_list.cmds.len();
        step(&mut doc, class(70, c, false));
        assert!(doc.current().unwrap().display_list.cmds.len() < cmds, "{c}");
    }
    // A far row whose shadow grows, still not drawn, isn't drawn again; scrolled near, the shadow it has now is.
    assert!(!matches!(step(&mut doc, class(70, "near", true)), Damage::Full));
    assert!(matches!(
        step(&mut doc, |d| _ = d.scroll_to(list, (0.0, 1000.0))),
        Damage::Full | Damage::Splice(_)
    ));
    step(&mut doc, |d| _ = d.scroll_to(list, (0.0, 0.0)));
    step(&mut doc, class(70, "near", false));
    // Scrolled a little, by a chunk, and back, every frame is a fresh one.
    for y in [10.0, 150.0, 300.0, 700.0, 1200.0, 0.0] {
        step(&mut doc, |d| _ = d.scroll_to(list, (0.0, y)));
    }
}

/// Counters whose glyphs change in number every frame draw as fresh frames do: each run grows and shrinks in
/// the room it was moved to, and moves again past it, and none of that piles up glyphs until the list is built
/// again.
#[test]
fn counters_change_length_in_place() {
    let mut cells = String::new();
    for i in 0..40 {
        cells.push_str(&format!(r#"<span id="n{i}">{i}</span>"#));
    }
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 12px }}
        .grid {{ display: grid; grid-template-columns: repeat(8, 1fr); gap: 2px }}
        span {{ text-align: right }}
    </style></head><body><div class="grid">{cells}</div></body></html>"#
    );
    let mut doc = Document::from_html("counters.html", &html);
    doc.update(viewport());
    let texts: Vec<NodeId> = (0..40)
        .map(|i| {
            let n = doc.element_by_id(&format!("n{i}")).unwrap();
            doc.tree().children(n).next().unwrap()
        })
        .collect();
    // Up to five digits and down to one, then to twelve, past any room a run was given.
    let width = |frame: usize, k: usize| match frame {
        0..40 => 1 + (frame * 7 + k * 3) % 5,
        40 => 12,
        _ => 1 + (frame + k) % 3,
    };
    for frame in 0..60 {
        let damage = step(&mut doc, |d| {
            for (k, &t) in texts.iter().enumerate() {
                let digits: String = (0..width(frame, k))
                    .map(|j| char::from(b'0' + ((frame + j) % 10) as u8))
                    .collect();
                d.set_text(t, &digits);
            }
        });
        assert!(matches!(damage, Damage::Paint(_)), "frame {frame}: {damage:?}");
    }
}

/// Scrolled into other chunks, a scroll container's children keep the units they were in, and every patch
/// after draws as a fresh frame does: through a hidden span in a row drawn anew, rows that hold scroll
/// containers of their own (which gain and lose their windows), and rows culled again.
#[test]
fn units_kept_through_chunks_match_fresh_frames() {
    let mut rows = String::new();
    for i in 0..80 {
        if i % 20 == 5 {
            rows.push_str(&format!(
                r#"<div class="row" id="r{i}"><div class="inner" id="in{i}"><p>a</p><p>b</p><p>c</p></div></div>"#
            ));
        } else {
            rows.push_str(&format!(
                r#"<div class="row" id="r{i}"><span id="s{i}">Row {i}</span></div>"#
            ));
        }
    }
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 14px }}
        .list {{ height: 100px; overflow-y: scroll; padding: 4px }}
        .row {{ height: 20px; border-bottom: 1px solid #ddd; background: white }}
        .inner {{ height: 20px; overflow-y: scroll }}
        p {{ margin: 0; height: 12px }}
        .hot {{ background: #fee }}
        .ghost {{ opacity: 0 }}
    </style></head><body><div class="list" id="list">{rows}</div></body></html>"#
    );
    let mut doc = Document::from_html("units.html", &html);
    doc.update(viewport());
    let list = doc.element_by_id("list").unwrap();
    let el = |doc: &Document, id: String| doc.element_by_id(&id).unwrap();
    let class = |id: String, c: &'static str, on: bool| move |d: &mut Document| _ = d.set_class(el(d, id), c, on);
    let to = |y: f32| move |d: &mut Document| _ = d.scroll_to(d.element_by_id("list").unwrap(), (0.0, y));
    // Hidden while culled, then drawn: the span stays in no unit, and showing it again repaints.
    step(&mut doc, class("s27".into(), "ghost", true));
    assert!(matches!(step(&mut doc, to(400.0)), Damage::Full));
    assert!(matches!(
        step(&mut doc, class("r23".into(), "hot", true)),
        Damage::Paint(_)
    ));
    step(&mut doc, class("s27".into(), "ghost", false));
    step(&mut doc, class("r27".into(), "ghost", true));
    // Back, culling them again, and on to rows with scroll containers of their own.
    step(&mut doc, to(0.0));
    step(&mut doc, class("s23".into(), "hot", true));
    for y in [840.0, 1000.0, 300.0, 1260.0, 0.0] {
        step(&mut doc, to(y));
        for i in [5, 25, 45, 65] {
            let inner = el(&doc, format!("in{i}"));
            step(&mut doc, |d| _ = d.scroll_to(inner, (0.0, 8.0)));
            step(&mut doc, class(format!("r{}", i + 1), "hot", y > 500.0));
        }
    }
    assert_eq!(doc.scroll_offset(list).1, 0.0);
}

/// A long list scrolls across chunks looking only at the rows near its window while they stay in order, and
/// as a fresh frame does once a row draws far outside its place (a shadow reaching rows away), then is back.
#[test]
fn rows_drawn_out_of_order_scroll_as_fresh_frames_do() {
    let rows: String = (0..400)
        .map(|i| format!(r#"<div class="row" id="r{i}">Row {i}</div>"#))
        .collect();
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 14px }}
        .list {{ height: 120px; overflow-y: scroll }}
        .row {{ height: 20px; background: white }}
        .up {{ box-shadow: 0 -900px 0 red }}
        .down {{ box-shadow: 0 900px 0 blue }}
    </style></head><body><div class="list" id="list">{rows}</div></body></html>"#
    );
    let mut doc = Document::from_html("order.html", &html);
    doc.update(viewport());
    let class = |id: &'static str, c: &'static str, on: bool| {
        move |d: &mut Document| _ = d.set_class(d.element_by_id(id).unwrap(), c, on)
    };
    let to = |y: f32| move |d: &mut Document| _ = d.scroll_to(d.element_by_id("list").unwrap(), (0.0, y));
    for y in [700.0, 1500.0, 3100.0, 400.0] {
        step(&mut doc, to(y));
    }
    // Row 200 draws 45 rows above itself, then row 100 as far below.
    step(&mut doc, class("r200", "up", true));
    for y in [3000.0, 3400.0, 3700.0, 4100.0, 2600.0] {
        step(&mut doc, to(y));
    }
    step(&mut doc, class("r100", "down", true));
    for y in [2500.0, 2900.0, 1200.0, 300.0, 6000.0, 0.0] {
        step(&mut doc, to(y));
    }
    // Both back in place: the next full build finds the rows in order again.
    step(&mut doc, class("r200", "up", false));
    step(&mut doc, class("r100", "down", false));
    for y in [3900.0, 1900.0, 2300.0, 0.0] {
        step(&mut doc, to(y));
    }
}

/// Rows added to a long list and taken out of it (a feed: the newest in at the top, the oldest out at the
/// bottom) are spliced into the list rather than built again, and draw as fresh frames do: at the top and
/// scrolled down, rows in the middle and at the end, several at once, while a row draws far out of its place,
/// and rows holding more than a row does.
#[test]
fn rows_added_and_removed_splice_as_fresh_frames_do() {
    let rows: String = (0..200)
        .map(|i| format!(r#"<div class="row"><span>Row {i}</span><span>{i}</span></div>"#))
        .collect();
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 14px }}
        .list {{ height: 600px; overflow-y: scroll }}
        .row {{ display: flex; justify-content: space-between; padding: 2px 8px; border-bottom: 1px solid #ccc }}
        .up {{ box-shadow: 0 -900px 0 red }}
        .card {{ background: #eef; border-radius: 4px; margin: 3px }}
        .card p {{ margin: 0; color: #336 }}
    </style></head><body><div class="list" id="list">{rows}</div></body></html>"#
    );
    let mut doc = Document::from_html("feed.html", &html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let list = doc.element_by_id("list").unwrap();
    let builds = |doc: &Document| {
        let index = &doc.current.as_ref().unwrap().1;
        (index.builds(), index.splices())
    };
    let row = |d: &Document, k: usize| {
        let mut n = d.tree().node(list).first_child();
        for _ in 0..k {
            n = d.tree().node(n.unwrap()).next_sibling();
        }
        n.unwrap()
    };
    let feed = move |k: usize| {
        move |d: &mut Document| {
            let (first, last) = (row(d, 0), d.tree().node(list).last_child().unwrap());
            d.remove(last).unwrap();
            let new = d.insert_clone(list, Some(first), first).unwrap();
            let mut span = d.tree().node(new).first_child();
            for text in [format!("New {k}"), k.to_string()] {
                let s = span.unwrap();
                d.set_text(d.tree().node(s).first_child().unwrap(), &text);
                span = d.tree().node(s).next_sibling();
            }
        }
    };
    let to = |y: f32| move |d: &mut Document| _ = d.scroll_to(list, (0.0, y));
    let before = builds(&doc);
    for k in 0..12 {
        step(&mut doc, feed(k));
    }
    assert_eq!(
        builds(&doc),
        (before.0, before.1 + 12),
        "a feed is spliced, not built again"
    );
    // Scrolled down, the rows move under the window: some into it, some out.
    step(&mut doc, to(1500.0));
    for k in 12..20 {
        step(&mut doc, feed(k));
    }
    // A row out of the middle, two in at the end, three in the middle at once, one out of view.
    step(&mut doc, |d| _ = d.remove(row(d, 80)));
    step(&mut doc, |d| {
        for _ in 0..2 {
            _ = d.insert_clone(list, None, row(d, 3));
        }
    });
    step(&mut doc, |d| {
        let at = row(d, 70);
        for k in 0..3 {
            _ = d.insert_html(
                list,
                Some(at),
                &format!(r#"<div class="card"><p>Card {k}</p><p>More</p></div>"#),
            );
        }
    });
    step(&mut doc, |d| _ = d.remove(row(d, 190)));
    step(&mut doc, to(0.0));
    let before = builds(&doc);
    for k in 20..26 {
        step(&mut doc, feed(k));
    }
    assert_eq!(
        builds(&doc),
        (before.0, before.1 + 6),
        "rows of other kinds are spliced too"
    );
    // A row that draws far above itself: the rows are looked at one by one, and still spliced.
    step(&mut doc, |d| _ = d.set_class(row(d, 40), "up", true));
    for k in 26..32 {
        step(&mut doc, feed(k));
    }
    step(&mut doc, to(900.0));
    for k in 32..36 {
        step(&mut doc, feed(k));
    }
    // Every row out, then rows back in.
    step(&mut doc, |d| {
        while let Some(r) = d.tree().node(list).first_child() {
            _ = d.remove(r);
        }
    });
    step(&mut doc, |d| {
        for k in 0..3 {
            _ = d.insert_html(
                list,
                None,
                &format!(r#"<div class="row"><span>a</span><span>{k}</span></div>"#),
            );
        }
    });
    for k in 36..40 {
        step(&mut doc, feed(k));
    }
}

/// A long list scrolled into other chunks slides its window along, the rows that left taken out of the list
/// and those that came drawn into it, rather than building it again, and draws as fresh frames do: down a
/// little and a lot, back, to the end, past a row that draws far outside its place, and with two lists at
/// once. A row that holds a scroll container that clips, coming into view, builds the list again.
#[test]
fn windows_slide_across_chunks_as_fresh_frames_do() {
    let rows = |n: usize, p: &str| -> String {
        (0..n)
            .map(|i| format!(r#"<div class="row" id="{p}{i}"><span>Row {i}</span><b>{i}</b></div>"#))
            .collect()
    };
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 14px }}
        .list {{ height: 300px; overflow-y: scroll }}
        .row {{ display: flex; justify-content: space-between; height: 20px; border-bottom: 1px solid #ccc }}
        .up {{ box-shadow: 0 -900px 0 red }}
        .inner {{ height: 20px; overflow-y: scroll }}
    </style></head><body><div class="list" id="a">{}</div><div class="list" id="b">{}</div></body></html>"#,
        rows(300, "a"),
        rows(100, "b")
    );
    let mut doc = Document::from_html("slide.html", &html);
    doc.update(viewport());
    let (a, b) = (doc.element_by_id("a").unwrap(), doc.element_by_id("b").unwrap());
    let builds = |doc: &Document| {
        let index = &doc.current.as_ref().unwrap().1;
        (index.builds(), index.splices())
    };
    let to = |list: NodeId, y: f32| move |d: &mut Document| _ = d.scroll_to(list, (0.0, y));
    let before = builds(&doc);
    let mut slid = 0;
    for y in [37.0, 151.0, 160.0, 320.0, 1000.0, 990.0, 400.0, 0.0, 9000.0, 3000.0] {
        if matches!(step(&mut doc, to(a, y)), Damage::Splice(_)) {
            slid += 1;
        }
    }
    assert!(slid >= 5, "{slid}");
    assert_eq!(builds(&doc), (before.0, before.1 + slid), "slid, not built again");
    // Both lists at once.
    let before = builds(&doc);
    step(&mut doc, |d| {
        _ = d.scroll_to(a, (0.0, 1500.0));
        _ = d.scroll_to(b, (0.0, 700.0));
    });
    assert_eq!(builds(&doc), (before.0, before.1 + 1));
    // A row that draws far above itself: the rows are looked at one by one, and still slide.
    step(&mut doc, |d| {
        _ = d.set_class(d.element_by_id("a200").unwrap(), "up", true)
    });
    let before = builds(&doc);
    for y in [3000.0, 3500.0, 3900.0, 4500.0, 2500.0] {
        step(&mut doc, to(a, y));
    }
    assert_eq!(builds(&doc).0, before.0);
    // A row holding a scroll container that clips, coming into view: built again.
    step(&mut doc, |d| {
        let row = d.element_by_id("a250").unwrap();
        _ = d.insert_html(row, None, r#"<div class="inner"><p>x</p><p>y</p></div>"#);
    });
    let before = builds(&doc);
    step(&mut doc, to(a, 5100.0));
    assert_eq!(builds(&doc).0, before.0 + 1);
    step(&mut doc, to(a, 0.0));
}

/// Rows striped by `:nth-child` and friends restripe as rows come and go and move: every row after the
/// change can be at a new position, and each frame draws as a fresh one does.
#[test]
fn nth_child_stripes_follow_inserts_removals_and_moves() {
    // With a selector that tests a row's ancestor's place (each row's subtree is styled again), and with
    // selectors that test only the rows' own (the rows are matched again, and what they hold restyled for
    // what it inherits).
    let ancestor = "li:nth-child(3n) span { color: #ff0000 }";
    let own = "li:nth-child(3n) { color: #ff0000 }";
    for extra in [ancestor, own] {
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; font-size: 12px }}
            li {{ height: 10px; background: #ffffff }}
            li:nth-child(odd) {{ background: #dddddd }}
            {extra}
            li:nth-last-child(-n+2) {{ height: 14px }}
            li:first-of-type, li:last-of-type {{ border-left: 2px solid #0000ff }}
            p:only-of-type {{ color: #00aa00 }}
        </style></head><body><ul id="l"><li id="r1"><span>1</span></li><li id="r2"><span>2</span></li>
            <li id="r3"><span>3</span></li><li id="r4"><span>4</span></li></ul></body></html>"#
        );
        let mut doc = Document::from_html("nth.html", &html);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let index = doc.index.as_ref().unwrap();
        assert!(index.positional());
        assert_eq!(index.positional_ancestors(), extra == ancestor);
        let l = doc.element_by_id("l").unwrap();
        let id = |d: &Document, s: &str| d.element_by_id(s).unwrap();
        // At the front, in the middle, at the end.
        step(&mut doc, |d| {
            _ = d.insert_html(l, Some(id(d, "r1")), r#"<li id="r0"><span>0</span></li>"#)
        });
        step(&mut doc, |d| {
            _ = d.insert_html(l, Some(id(d, "r3")), r#"<li id="m"><span>m</span></li>"#)
        });
        step(&mut doc, |d| {
            _ = d.insert_html(l, None, r#"<li id="r5"><span>5</span></li>"#)
        });
        // Something that isn't an li, which counts for `nth-child` but not `of-type`.
        step(&mut doc, |d| _ = d.insert_html(l, Some(id(d, "r2")), "<p>note</p>"));
        step(&mut doc, |d| _ = d.move_node(id(d, "r5"), l, Some(id(d, "r0"))));
        step(&mut doc, |d| _ = d.remove(id(d, "r0")));
        step(&mut doc, |d| _ = d.remove(id(d, "m")));
        step(&mut doc, |d| _ = d.remove(id(d, "r5")));
        // Text between the rows counts for nothing.
        step(&mut doc, |d| _ = d.insert_html(l, Some(id(d, "r1")), "loose"));
        // Several in one update, and a row's own content.
        step(&mut doc, |d| {
            _ = d.remove(id(d, "r1"));
            _ = d.insert_html(l, None, r#"<li id="r6"><span>6</span></li><li><span>7</span></li>"#);
            _ = d.insert_html(id(d, "r2"), None, "<b>more</b>");
        });
    }
}

/// A scroll container that overflows draws its scrollbars over its content, and draws them as a fresh frame
/// does as it scrolls, as its content grows past it in place and shrinks back, and as its style changes; its
/// range for them is what a fresh measure finds.
#[test]
fn scrollbars_draw_as_fresh_frames_do() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 13px }
        .list { width: 200px; height: 100px; overflow-y: auto }
        .row { height: 30px; white-space: nowrap }
        .tall { height: 400px }
        .thin { scrollbar-width: thin }
        .none { scrollbar-width: none }
        .colored { scrollbar-color: #ff0000 #0000ff }
    </style></head><body><div class="list" id="list">
        <div class="row" id="r0">one</div><div class="row">two</div><div class="row">three</div>
        <div class="row">four</div><div class="row">five</div>
    </div></body></html>"#;
    let mut doc = Document::from_html("bars.html", html);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let list = doc.element_by_id("list").unwrap();
    let r0 = doc.element_by_id("r0").unwrap();
    let row = doc.tree().children(r0).next().unwrap();
    // The thumbs drawn, as (x, y, w, h).
    let thumbs = |doc: &Document| -> Vec<[f32; 4]> {
        let list = &doc.current().unwrap().display_list;
        list.cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Fill { shape, .. } if shape.radii[0] > 0.0 && shape.rect.w.min(shape.rect.h) <= 8.0 => {
                    Some([shape.rect.x, shape.rect.y, shape.rect.w, shape.rect.h])
                }
                _ => None,
            })
            .collect()
    };
    let fresh_range = |doc: &Document| doc.scroll_range(list).filter(|&(w, h)| w > 0.0 || h > 0.0);
    let check = |doc: &Document, what: &str| {
        assert_eq!(doc.media.scroll_range.get(&list).copied(), fresh_range(doc), "{what}");
    };
    // 150px of rows in 100: a thumb two thirds of the lane, inset 2px from its edges.
    check(&doc, "first");
    assert_eq!(thumbs(&doc), vec![[190.0, 2.0, 8.0, 96.0 * 100.0 / 150.0]]);
    step(&mut doc, |d| {
        d.scroll_to(list, (0.0, 50.0));
    });
    assert_eq!(thumbs(&doc), vec![[190.0, 2.0 + 96.0 / 3.0, 8.0, 64.0]]);
    // A row grows past the list's width in place: a horizontal bar, and the vertical one shortened for it.
    step(&mut doc, |d| {
        d.set_text(row, "a row of text long enough to reach well past the list's edge");
    });
    check(&doc, "grown");
    assert_eq!(thumbs(&doc).len(), 2);
    step(&mut doc, |d| {
        d.set_text(row, "one");
    });
    check(&doc, "shrunk");
    assert_eq!(thumbs(&doc).len(), 1);
    step(&mut doc, |d| {
        d.set_class(list, "thin", true);
    });
    assert_eq!(thumbs(&doc)[0][0], 194.0);
    step(&mut doc, |d| {
        d.set_class(list, "colored", true);
    });
    step(&mut doc, |d| {
        d.scroll_to(list, (0.0, 10.0));
    });
    step(&mut doc, |d| {
        d.set_class(list, "none", true);
    });
    assert!(thumbs(&doc).is_empty());
    step(&mut doc, |d| {
        d.set_class(list, "none", false);
        d.set_class(list, "tall", true);
    });
    check(&doc, "tall");
    assert!(thumbs(&doc).is_empty(), "nothing to scroll to");
    step(&mut doc, |d| {
        d.set_class(list, "tall", false);
    });
    check(&doc, "back");
    assert_eq!(thumbs(&doc).len(), 1);
}

/// How far a scrolled container scrolls, as its content is laid out again in place, is what a fresh measure
/// finds: through text that reaches furthest and shrinks, text that passes it, text a box inside clips, an
/// absolutely positioned row, and a row that wraps onto more lines and back; mostly taken in from what changed.
#[test]
fn scroll_ranges_kept_in_place_match_fresh() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 13px }
        .list { width: 200px; height: 100px; overflow: scroll; position: relative; padding: 3px }
        .row { white-space: nowrap }
        .wrap { width: 150px }
        .clip { overflow: hidden; width: 40px; white-space: nowrap }
        .abs { position: absolute; top: 120px; left: 10px; white-space: nowrap }
    </style></head><body><div class="list" id="list">
        <div class="row" id="r0">first</div>
        <div class="row" id="r1">second</div>
        <div class="row" id="r2">third</div>
        <div class="clip" id="c">clipped</div>
        <div class="wrap" id="w">short</div>
        <div class="abs" id="a">placed</div>
        <div class="row" id="r3">last</div>
    </div></body></html>"#;
    let mut doc = Document::from_html("scroll.html", html);
    doc.update(viewport());
    let list = doc.element_by_id("list").unwrap();
    let text = |doc: &Document, id: &str| {
        let el = doc.element_by_id(id).unwrap();
        doc.tree().children(el).next().unwrap()
    };
    let long = "a row of text long enough to reach well past the list";
    let frames: [&[(&str, &str)]; 8] = [
        &[("r0", long)],
        &[("r1", "a little longer")],
        // What reached furthest shrinks: the next furthest is.
        &[("r0", "short")],
        &[("c", long), ("a", "placed further along than the rest of them all")],
        &[("w", "words enough to wrap this box onto lines below the rest")],
        &[("r2", long), ("r3", "x")],
        &[("w", "short"), ("a", "p")],
        &[("r2", "t")],
    ];
    doc.scroll_to(list, (1000.0, 1000.0));
    step(&mut doc, |_| {});
    for (f, changes) in frames.iter().enumerate() {
        step(&mut doc, |d| {
            for &(id, s) in *changes {
                let t = text(d, id);
                d.set_text(t, s);
            }
        });
        let fresh = doc.scroll_range(list).unwrap();
        let kept = doc.scroll_ranges.iter().find(|(n, _)| *n == list).map(|&(_, r)| r);
        assert_eq!(kept, Some(fresh), "frame {f}");
        let offset = doc.scroll_offset(list);
        assert!(
            offset.0 <= fresh.0 && offset.1 <= fresh.1,
            "frame {f}: {offset:?} in {fresh:?}"
        );
        // Scrolled as far as it goes again, for the next frame to clamp.
        doc.scroll_to(list, (1000.0, 1000.0));
        step(&mut doc, |_| {});
    }
    let updates = doc.extents.iter().find(|e| e.node == list).unwrap().updates;
    assert!(updates >= 4, "{updates} taken in place");
}

/// A table of numbers that all change every frame draws as a fresh frame does, through numbers that grow and
/// shrink, cells that underline, shadow or cut their text, and a cell restyled in the same frame.
#[test]
fn number_tables_draw_as_fresh_frames() {
    let mut cells = String::new();
    for i in 0..24 {
        let class = ["", "u", "s", "c", "g", ""][i % 6];
        cells.push_str(&format!(r#"<span class="{class}" id="n{i}">{i}.00</span>"#));
    }
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 13px }}
        .grid {{ display: grid; grid-template-columns: repeat(6, 1fr); gap: 4px }}
        span {{ text-align: right }}
        .u {{ text-decoration: underline }}
        .s {{ text-shadow: 1px 1px 2px #0008 }}
        .c {{ overflow: hidden; text-overflow: ellipsis; white-space: nowrap }}
        .g {{ transform: translateX(2px) }}
        .hot {{ color: #c00 }}
    </style></head><body><div class="grid">{cells}</div></body></html>"#
    );
    let mut doc = Document::from_html("numbers.html", &html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    let texts: Vec<NodeId> = (0..24)
        .map(|i| {
            let el = doc.element_by_id(&format!("n{i}")).unwrap();
            doc.tree().children(el).next().unwrap()
        })
        .collect();
    let hot = doc.element_by_id("n6").unwrap();
    let frames = [
        "{}.25", "{}.50", "{}.75", "1{}.5", "{}", "-{}.125", "{}.00", "{}.10", "9{}9.99", "{}.20",
    ];
    for (f, pattern) in frames.iter().enumerate() {
        let d = step(&mut doc, |d| {
            for (i, &t) in texts.iter().enumerate() {
                d.set_text(t, &pattern.replace("{}", &i.to_string()));
            }
            if f % 3 == 2 {
                d.set_class(hot, "hot", f % 2 == 0);
            }
        });
        assert!(matches!(d, Damage::Paint(_)), "{pattern}: {d:?}");
    }
}

/// Turning installed fonts on or off draws as a fresh frame does, whatever fonts the machine has.
#[test]
fn system_fonts_draw_as_fresh_frames() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 15px }
        .serif { font-family: serif } .mono { font-family: "Courier New", monospace }
        .ui { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif }
    </style></head><body><p class="serif">Serif text</p><p class="mono">Mono 0123</p>
    <p class="ui">Interface 中文 ☃</p></body></html>"#;
    let mut doc = Document::from_html("fonts.html", html);
    assert_eq!(doc.update(viewport()), Damage::Full);
    let off = doc.current().unwrap().display_list.clone();
    for on in [true, false, true] {
        assert_eq!(step(&mut doc, |d| d.set_system_fonts(on)), Damage::Full);
    }
    doc.set_system_fonts(false);
    doc.update(viewport());
    assert_eq!(doc.current().unwrap().display_list, off, "off again draws as before");
}

#[test]
fn scrollers_hidden_and_shown_match_fresh_frames() {
    let rows: String = (0..20).map(|i| format!(r#"<div class="row">Row {i}</div>"#)).collect();
    let html = format!(
        r#"<html><head><style>
        body {{ margin: 0; font-size: 14px }}
        .list {{ height: 300px; overflow-y: auto }}
        .row {{ height: 20px }}
        .inner {{ height: 60px; overflow: auto }}
        .gone {{ display: none }}
    </style></head><body><div class="list"><div class="row">Head</div><div class="inner" id="inner">{rows}</div>{rows}</div></body></html>"#
    );
    let mut doc = Document::from_html("inner.html", &html);
    doc.update(viewport());
    let inner = doc.element_by_id("inner").unwrap();
    // Hidden, the inner scroller takes its window with it; shown again, it has one again.
    step(&mut doc, |d| _ = d.set_class(inner, "gone", true));
    step(&mut doc, |d| _ = d.set_class(inner, "gone", false));
    step(&mut doc, |d| _ = d.remove(inner));
    // Fixed ones, laid out after the rest, the same.
    let mut doc = Document::from_html(
        "pop.html",
        &format!(
            r#"<html><head><style>body {{ margin: 0 }} .gone {{ display: none }} .pop {{ position: fixed; left: 0; top: 0; max-height: 50px; overflow: auto }}</style></head><body><nav><div><b>File</b><div class="pop" id="pop">{rows}</div></div><div><b>Edit</b><div class="pop gone" id="other">{rows}</div></div></nav></body></html>"#
        ),
    );
    doc.update(viewport());
    let (pop, other) = (doc.element_by_id("pop").unwrap(), doc.element_by_id("other").unwrap());
    step(&mut doc, |d| _ = d.set_translate(pop, Some((30.0, 20.0))));
    step(&mut doc, |d| _ = d.set_class(pop, "gone", true));
    step(&mut doc, |d| _ = d.set_class(pop, "gone", false));
    // One shown as the other is hidden, as a menu bar's menus are.
    step(&mut doc, |d| {
        d.set_class(pop, "gone", true);
        d.set_class(other, "gone", false);
    });
}
