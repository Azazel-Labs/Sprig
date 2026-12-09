use super::*;

#[test]
fn blocks_stack_inside_body_margin() {
    let p = page(
        r#"<div id="a"></div><div id="b"></div>"#,
        "div { height: 20px } #b { margin-top: 10px }",
        fixed(400.0, 300.0),
    );
    assert_eq!(p.by_id("a").rect, Rect::new(8.0, 8.0, 384.0, 20.0));
    assert_eq!(p.by_id("b").rect, Rect::new(8.0, 38.0, 384.0, 20.0));
    assert_eq!(p.result.size, (400.0, 300.0));
}

/// Positioning makes an inline box block-level: it's laid out where it says, beside text or alone.
#[test]
fn absolute_inline_boxes_are_laid_out() {
    let p = page(
        r#"<div id="t">text<span id="a"></span></div><div id="e"><span id="b"></span></div>"#,
        "body { margin: 0 } div { position: relative; width: 100px }
         span { position: absolute; left: 3px; top: 2px; width: 5px; height: 6px }",
        fixed(400.0, 300.0),
    );
    let t = p.by_id("t").rect;
    assert_eq!(p.by_id("a").rect, Rect::new(3.0, t.y + 2.0, 5.0, 6.0));
    let e = p.by_id("e").rect;
    assert_eq!(e.h, 0.0);
    assert_eq!(p.by_id("b").rect, Rect::new(3.0, e.y + 2.0, 5.0, 6.0));
}

/// An absolute box is placed against its nearest positioned ancestor, not its parent, and read out under it,
/// so a static box between them that clips doesn't clip it.
#[test]
fn absolute_boxes_are_placed_against_the_nearest_positioned_ancestor() {
    let p = page(
        r#"<div id="cb"><div id="mid"><div id="abs"></div></div></div>"#,
        "body { margin: 0 } #cb { position: relative; margin: 20px; height: 100px }
         #mid { margin-left: 30px; height: 50px; overflow: hidden }
         #abs { position: absolute; left: 5px; top: 6px; width: 10px; height: 10px }",
        fixed(400.0, 300.0),
    );
    assert_eq!(p.by_id("abs").rect, Rect::new(25.0, 26.0, 10.0, 10.0));
    assert_eq!(p.ids(p.result.children(p.by_id("cb"))), ["mid", "abs"]);
    assert!(p.ids(p.result.children(p.by_id("mid"))).is_empty());
}

/// `static` is the initial position: its insets do nothing.
#[test]
fn static_boxes_ignore_insets() {
    let p = page(
        r#"<div id="s"></div><div id="r"></div>"#,
        "body { margin: 0 } div { height: 10px; left: 7px; top: 3px } #r { position: relative }",
        fixed(400.0, 300.0),
    );
    assert_eq!(p.by_id("s").rect, Rect::new(0.0, 0.0, 400.0, 10.0));
    assert_eq!(p.by_id("r").rect, Rect::new(7.0, 13.0, 400.0, 10.0));
}

/// A fixed box is placed against the viewport and read out at the top, out of every box it's in, unless a
/// transform holds it.
#[test]
fn fixed_boxes_are_placed_against_the_viewport() {
    let p = page(
        r#"<div id="list"><div id="pin"></div></div><div id="moved"><div id="held"></div></div>"#,
        "body { margin: 0 } #list { position: relative; margin: 40px; height: 50px; overflow: auto }
         #pin { position: fixed; right: 10px; bottom: 20px; width: 30px; height: 40px }
         #moved { margin-left: 50px; height: 20px; transform: rotate(0deg) }
         #held { position: fixed; left: 1px; top: 2px; width: 5px; height: 5px }",
        fixed(400.0, 300.0),
    );
    assert_eq!(p.by_id("pin").rect, Rect::new(360.0, 240.0, 30.0, 40.0));
    assert!(p.ids(p.result.children(p.by_id("list"))).is_empty());
    assert_eq!(p.ids(p.result.root()), ["pin"]);
    assert_eq!(p.by_id("held").rect, Rect::new(51.0, 132.0, 5.0, 5.0));
    assert_eq!(p.ids(p.result.children(p.by_id("moved"))), ["held"]);
}

/// Paint order in a stacking context: negative `z-index` under the in-flow boxes, positioned boxes over them,
/// and positive `z-index` over those, lifted out of a box that isn't a stacking context. A flex item's
/// `z-index` counts unpositioned.
#[test]
fn z_index_orders_and_lifts_boxes() {
    let p = page(
        r#"<div id="sc"><div id="a"><div id="up"></div></div><div id="b"></div><div id="down"></div>
        <div id="rel"></div><div id="kept"><div id="in"></div></div></div>
        <div id="row"><div id="f1"></div><div id="f2"></div></div>"#,
        "#sc { position: relative; z-index: 0 }
         #up { position: relative; z-index: 2 } #down { position: relative; z-index: -1 }
         #rel { position: relative } #kept { opacity: 0.5 } #in { position: relative; z-index: 5 }
         #row { display: flex } #f1 { z-index: 1 }",
        fixed(400.0, 300.0),
    );
    assert_eq!(
        p.ids(p.result.children(p.by_id("sc"))),
        ["down", "a", "b", "kept", "rel", "up"]
    );
    assert!(p.ids(p.result.children(p.by_id("a"))).is_empty());
    assert_eq!(p.ids(p.result.children(p.by_id("kept"))), ["in"]);
    assert_eq!(p.ids(p.result.children(p.by_id("row"))), ["f2"]);
}

#[test]
fn flex_row_with_gap_and_grow() {
    let p = page(
        r#"<div id="row"><div id="a"></div><div id="b"></div></div>"#,
        "body { margin: 0 } #row { display: flex; gap: 10px; height: 50px; padding: 5px }
         #a { width: 100px } #b { flex: 1 }",
        fixed(400.0, 300.0),
    );
    assert_eq!(p.by_id("a").rect, Rect::new(5.0, 5.0, 100.0, 50.0));
    assert_eq!(p.by_id("b").rect, Rect::new(115.0, 5.0, 280.0, 50.0));
    assert_eq!(p.by_id("row").content_box(), Rect::new(5.0, 5.0, 390.0, 50.0));
}

#[test]
fn grid_columns_share_free_space() {
    let p = page(
        r#"<div id="g"><div id="a"></div><div id="b"></div><div id="c"></div><div id="d"></div></div>"#,
        "body { margin: 0 } #g { display: grid; grid-template-columns: repeat(3, 1fr); column-gap: 6px }
         #g > div { height: 10px } #d { grid-column: span 2 }",
        fixed(306.0, 300.0),
    );
    assert_eq!(p.by_id("b").rect.x, 104.0);
    assert_eq!(p.by_id("c").rect.w, 98.0);
    assert_eq!(p.by_id("d").rect, Rect::new(0.0, 10.0, 202.0, 10.0));
}

#[test]
fn text_wraps_and_sizes_its_container() {
    let words = "word ".repeat(40);
    let p = page(
        &format!(r#"<div id="t">{words}</div>"#),
        "body { margin: 0 } #t { width: 120px; font-size: 16px; line-height: 20px }",
        fixed(400.0, 300.0),
    );
    let t = &p.result.texts[0];
    assert!(t.paragraph.lines.len() > 5, "{} lines", t.paragraph.lines.len());
    assert!(t.paragraph.lines.iter().all(|l| l.width <= 120.0 + 0.01));
    let h = p.by_id("t").rect.h;
    assert!((h - 20.0 * t.paragraph.lines.len() as f32).abs() < 0.5, "height {h}");
}

#[test]
fn a_box_of_only_text_is_its_text() {
    // Laid out as one sprig-flow leaf: the text sits in the content box, as wide as it, and as tall as its lines.
    let p = page(
        r#"<div id="a">some words</div><div id="b">text taller than its box</div><div id="c">after</div>"#,
        "body { margin: 0; font-size: 16px; line-height: 20px }
         #a { padding: 4px 6px; border: 2px solid; width: 200px }
         #b { height: 5px }",
        Viewport {
            width: 400.0,
            height: 10.0,
            auto_height: true,
        },
    );
    let a = p.by_id("a");
    assert_eq!(a.rect, Rect::new(0.0, 0.0, 216.0, 32.0));
    assert_eq!(p.result.children(a), [Item::Text(0)]);
    assert_eq!(p.result.texts[0].rect, Rect::new(8.0, 6.0, 200.0, 20.0));
    // Text overflowing a fixed height still reaches past it, and the next box starts after the box.
    assert_eq!(p.result.texts[1].rect.h, 20.0);
    assert_eq!(p.by_id("c").rect.y, 37.0);
    assert_eq!(p.result.size, (400.0, 57.0));
}

#[test]
fn whitespace_collapses_across_inline_elements() {
    let p = page(
        "<p id=\"p\">\n   Hello   <b> big </b>\n  world <br>  next  </p>",
        "",
        fixed(400.0, 300.0),
    );
    let t = &p.result.texts[0];
    assert_eq!(t.content.text, "Hello big world\nnext");
    assert_eq!(t.content.spans.len(), 1);
    assert_eq!(&t.content.text[t.content.spans[0].range.clone()], "big ");
    assert_eq!(t.content.runs.len(), 3, "{:?}", t.content.runs);
    assert_eq!(t.paragraph.lines.len(), 2);
}

#[test]
fn whitespace_between_blocks_makes_no_leaves() {
    let p = page("<div>\n  <div>a</div>\n  <div>b</div>\n</div>", "", fixed(400.0, 300.0));
    assert_eq!(p.result.texts.len(), 2);
}

#[test]
fn pre_keeps_spaces_and_newlines() {
    let p = page(
        "<div id=\"x\">a  b\nc</div>",
        "#x { white-space: pre }",
        fixed(400.0, 300.0),
    );
    assert_eq!(p.result.texts[0].content.text, "a  b\nc");
    assert_eq!(p.result.texts[0].paragraph.lines.len(), 2);
}

#[test]
fn buttons_fit_their_label() {
    let p = page(r#"<button id="b">OK</button>"#, "", fixed(400.0, 300.0));
    let b = p.by_id("b");
    assert!(b.rect.w > 20.0 && b.rect.w < 60.0, "{:?}", b.rect);
    let label = &p.result.texts[0];
    // Centered in the content box.
    let c = b.content_box();
    assert!((label.rect.x - c.x - (c.w - label.rect.w) / 2.0).abs() < 0.5);
}

#[test]
fn automatic_height_fits_content() {
    let p = page(
        r#"<div id="a"></div>"#,
        "div { height: 1000px }",
        Viewport {
            width: 300.0,
            height: 200.0,
            auto_height: true,
        },
    );
    assert_eq!(p.result.size, (300.0, 1016.0));
}

#[test]
fn floats_place_clear_and_paint_after_flow() {
    let p = page(
        r#"<div id="w"><div id="l"></div><div id="r"></div><div id="fr"></div><div id="c"></div><span id="s"></span></div>"#,
        "#w { width: 300px } #l { float: left; width: 50px; height: 40px }
         #r { float: right; width: 60px; height: 20px } #fr { display: flow-root; height: 10px }
         #c { clear: both; height: 10px } #s { float: left; width: 20px; height: 20px }",
        fixed(400.0, 300.0),
    );
    assert_eq!(p.by_id("l").rect, Rect::new(8.0, 8.0, 50.0, 40.0));
    assert_eq!(p.by_id("r").rect, Rect::new(248.0, 8.0, 60.0, 20.0));
    // A formatting context of its own fits beside the floats.
    assert_eq!(p.by_id("fr").rect, Rect::new(58.0, 8.0, 190.0, 10.0));
    assert_eq!(p.by_id("c").rect, Rect::new(8.0, 48.0, 300.0, 10.0));
    // A floated span is block-level: it takes its width and height.
    assert_eq!(p.by_id("s").rect, Rect::new(8.0, 58.0, 20.0, 20.0));
    // The floats don't make the block they're in, which isn't a formatting context, any taller.
    assert_eq!(p.by_id("w").rect.h, 50.0);
    // The floats paint after the in-flow blocks.
    let w = p.by_id("w");
    let order: Vec<f32> = p
        .result
        .children(w)
        .iter()
        .map(|item| match *item {
            Item::Box(b) => p.result.boxes[b].rect.w,
            Item::Text(_) => 0.0,
        })
        .collect();
    assert_eq!(order, [190.0, 300.0, 50.0, 60.0, 20.0]);
}

#[test]
fn absolute_boxes_paint_after_flow() {
    let p = page(
        r#"<div id="w"><div id="abs"></div><div id="flow"></div></div>"#,
        "#w { position: relative; height: 100px } #abs { position: absolute; left: 10px; top: 20px;
         width: 5px; height: 5px } #flow { height: 10px }",
        fixed(400.0, 300.0),
    );
    let w = p.by_id("w");
    assert_eq!(p.by_id("abs").rect, Rect::new(18.0, 28.0, 5.0, 5.0));
    let last = *p.result.children(w).last().unwrap();
    assert_eq!(
        last,
        Item::Box(p.result.boxes.iter().position(|b| b.rect.w == 5.0).unwrap())
    );
}

#[test]
fn relative_units_resolve() {
    let p = page(
        r#"<div id="a"></div>"#,
        "html { font-size: 20px } body { margin: 0 } #a { width: 50vw; height: 2rem; padding-left: 1em }",
        fixed(400.0, 300.0),
    );
    assert_eq!(p.by_id("a").rect.h, 40.0);
    assert_eq!(p.by_id("a").rect.w, 220.0);
}
