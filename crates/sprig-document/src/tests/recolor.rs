//! Boxes restyled in their colors alone, recolored in place: each step draws as a fresh frame does.

use super::*;

/// Whether a patch changed only commands that draw in a color: fills, borders, shadows and glyph runs.
fn recolored_only(doc: &Document, damage: &Damage) -> bool {
    let Damage::Paint(ranges) = damage else { return false };
    let cmds = &doc.current().unwrap().display_list.cmds;
    !ranges.is_empty()
        && ranges.iter().flat_map(|r| r.clone()).all(|c| {
            matches!(
                cmds[c],
                Cmd::Fill { .. } | Cmd::Border { .. } | Cmd::Shadow { .. } | Cmd::Glyphs { .. }
            )
        })
}

const THEMED: &str = r#"<html id="h"><head><style>
    :root { --bg: #ffffff; --panel: #f4f4f4; --text: #222222; --line: #cccccc; --ring: #3366ff }
    .dark { --bg: #111111; --panel: #1e1e1e; --text: #eeeeee; --line: #444444; --ring: #ffcc00 }
    body { margin: 0; font-size: 14px; background: var(--bg); color: var(--text) }
    .card { padding: 8px; margin: 4px; background: var(--panel); border: 1px solid var(--line); border-radius: 6px }
    .double { border: 6px double var(--line) }
    .groove { border: 4px groove var(--line) }
    .sides { border-style: solid dashed; border-color: var(--line) var(--ring) }
    .ring { outline: 2px solid var(--ring); outline-offset: 2px }
    .ring2 { outline: 6px double var(--ring) }
    .shadow { box-shadow: 0 2px 4px var(--line) }
    .clip { overflow: hidden }
    .moved { transform: translateX(3px) }
</style></head><body>
    <div class="card" id="a"><p>Plain card</p></div>
    <div class="card double"><p>Double</p></div>
    <div class="card groove ring"><p>Groove with an outline</p></div>
    <div class="card sides ring2"><p>Sides</p></div>
    <div class="card shadow"><p>Shadowed</p></div>
    <div class="card clip"><p>Clipped</p></div>
    <div class="card moved"><p>Moved</p></div>
</body></html>"#;

#[test]
fn a_theme_switch_recolors_in_place() {
    let mut doc = Document::from_html("themed.html", THEMED);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let html = doc.element_by_id("h").unwrap();
    for on in [true, false, true] {
        let damage = step(&mut doc, |d| _ = d.set_class(html, "dark", on));
        assert!(recolored_only(&doc, &damage), "{on}: {damage:?}");
    }
}

#[test]
fn a_hover_recolors_in_place() {
    let mut doc = Document::from_html("live.html", LIVE);
    doc.update(viewport());
    let a = doc.element_by_id("a").unwrap();
    let damage = step(&mut doc, |d| d.set_hovered(User::FIRST, Some(a)));
    assert!(recolored_only(&doc, &damage), "{damage:?}");
    let damage = step(&mut doc, |d| d.set_hovered(User::FIRST, None));
    assert!(recolored_only(&doc, &damage), "{damage:?}");
}

/// Colors that transition are recolored as they start and turn back, a ring that goes transparent kept while
/// it runs.
#[test]
fn transitioned_colors_recolor_in_place() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 14px; color: #000000 }
        #a { width: 20px; height: 20px; background: #ff0000; border: 2px solid #00ff00;
             transition: background-color 1s linear, border-color 1s linear, color 1s linear }
        #a.on { background: #0000ff; border-color: transparent; color: #ffffff }
    </style></head><body><div id="a">x</div></body></html>"#;
    let mut doc = Document::from_html("tr.html", html);
    doc.update(viewport());
    let a = doc.element_by_id("a").unwrap();
    step(&mut doc, |d| _ = d.set_class(a, "on", true));
    assert!(!doc.transitions().is_empty());
    step(&mut doc, |d| d.set_time(0.5));
    let damage = step(&mut doc, |d| _ = d.set_class(a, "on", false));
    assert!(matches!(damage, Damage::Paint(_)), "{damage:?}");
    step(&mut doc, |d| d.set_time(0.75));
    step(&mut doc, |d| _ = d.set_class(a, "on", true));
    step(&mut doc, |d| d.set_time(3.0));
    assert!(doc.transitions().is_empty());
}

#[test]
fn current_color_borders_recolor_in_place() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 14px }
        .box { padding: 4px; margin: 4px; color: #aa0000; border: 2px solid currentColor; outline: 1px dotted }
        .box.on { color: #0000aa }
        .double { border: 6px double }
        .ridge { border: 4px ridge; background: currentColor }
    </style></head><body>
        <div class="box" id="a">one</div><div class="box double" id="b">two</div>
        <div class="box ridge" id="c">three</div>
    </body></html>"#;
    let mut doc = Document::from_html("current.html", html);
    doc.update(viewport());
    for id in ["a", "b", "c"] {
        let n = doc.element_by_id(id).unwrap();
        let damage = step(&mut doc, |d| _ = d.set_class(n, "on", true));
        assert!(recolored_only(&doc, &damage), "{id}: {damage:?}");
    }
}

/// A color that changes with something else is patched whole, as one that makes a ring or a fill come or go is.
#[test]
fn colors_changed_with_more_are_patched_whole() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 14px }
        .box { padding: 4px; margin: 4px; background: #eeeeee; border: 1px solid #cccccc }
        .pad { background: #ddddff; padding: 8px }
        .fade { background: #ddddff; opacity: 0.5 }
        .shadow { box-shadow: 0 1px 2px #000000 }
        .shadow.on { background: #ddddff; box-shadow: 0 1px 2px #ff0000 }
        .clear { border-color: transparent; background: transparent }
        .show { outline: 2px solid transparent }
        .show.on { outline-color: #ff0000 }
        .tint { background: #ffdddd }
    </style></head><body>
        <div class="box" id="a">a</div><div class="box shadow" id="b">b</div>
        <div class="box show" id="c">c</div>
    </body></html>"#;
    let mut doc = Document::from_html("more.html", html);
    doc.update(viewport());
    let (a, b, c) = (
        doc.element_by_id("a").unwrap(),
        doc.element_by_id("b").unwrap(),
        doc.element_by_id("c").unwrap(),
    );
    step(&mut doc, |d| _ = d.set_class(a, "pad", true));
    step(&mut doc, |d| _ = d.set_class(a, "pad", false));
    step(&mut doc, |d| _ = d.set_class(a, "fade", true));
    step(&mut doc, |d| _ = d.set_class(a, "fade", false));
    step(&mut doc, |d| _ = d.set_class(b, "on", true));
    // A border and background gone transparent are commands fewer: built again.
    assert_eq!(step(&mut doc, |d| _ = d.set_class(a, "clear", true)), Damage::Full);
    assert_eq!(step(&mut doc, |d| _ = d.set_class(a, "clear", false)), Damage::Full);
    // An outline that shows is a command more.
    assert_eq!(step(&mut doc, |d| _ = d.set_class(c, "on", true)), Damage::Full);
    // One recolored box with one changed in more, in the same update.
    let damage = step(&mut doc, |d| {
        d.set_class(c, "on", false);
        d.set_class(b, "on", false);
    });
    assert_eq!(damage, Damage::Full);
    let damage = step(&mut doc, |d| {
        d.set_class(b, "on", true);
        d.set_class(a, "pad", true);
    });
    assert!(matches!(damage, Damage::Paint(_) | Damage::Full), "{damage:?}");
    // Recolored and moved by a translate in the same update, it's drawn through a transform it didn't have.
    step(&mut doc, |d| _ = d.set_class(a, "pad", false));
    step(&mut doc, |d| {
        d.set_class(c, "tint", true);
        d.set_translate(c, Some((3.0, 1.0)));
    });
    step(&mut doc, |d| _ = d.set_class(c, "tint", false));
    step(&mut doc, |d| {
        d.set_class(c, "tint", true);
        d.set_translate(c, None);
    });
}

/// Under a solid, opaque border 2px wide or more the background fills a pixel inside it, its edge hidden. A
/// border turned see-through brings the fill back out to the edge, so that recolor patches the fill whole; one
/// that stays opaque still recolors in place.
#[test]
fn a_border_turned_see_through_fills_to_the_edge_again() {
    let html = r##"<html><head><style>
        body { margin: 0 }
        #a { width: 40px; height: 20px; background: #ffcc00; border: 3px solid #141414; border-radius: 8px;
             box-shadow: 6px 6px 0 #141414 }
        #b { width: 40px; height: 20px; background: #ffcc00; border: 3px solid #141414 }
        #a.fade, #b.fade { border-color: rgba(20, 20, 20, 0.5) }
        #b.other { border-color: #2348ff }
    </style></head><body><div id="a"></div><div id="b"></div></body></html>"##;
    let mut doc = Document::from_html("edge.html", html);
    doc.update(viewport());
    let (a, b) = (doc.element_by_id("a").unwrap(), doc.element_by_id("b").unwrap());
    let fill_w = |doc: &Document| {
        let list = &doc.current().unwrap().display_list;
        list.cmds.iter().find_map(|c| match c {
            Cmd::Fill {
                shape,
                paint: sprig_paint::Paint::Solid(_),
            } if shape.rect.y > 20.0 => Some(shape.rect.w),
            _ => None,
        })
    };
    assert_eq!(fill_w(&doc), Some(44.0), "a pixel inside the 46px border box");
    for on in [true, false] {
        step(&mut doc, |d| {
            _ = d.set_class(a, "fade", on);
            _ = d.set_class(b, "fade", on);
        });
        assert_eq!(fill_w(&doc), Some(if on { 46.0 } else { 44.0 }));
    }
    let damage = step(&mut doc, |d| _ = d.set_class(b, "other", true));
    assert!(recolored_only(&doc, &damage), "{damage:?}");
}
