//! `vertical-align`: text and inline boxes raised, lowered, or set at their line's top or bottom.

use super::*;

const CSS: &str = "body { margin: 0 } #p { font-size: 16px; line-height: 20px; width: 300px }";

/// The text leaf holding `s`, the glyph of its `n`th character (counting bytes), and that glyph's line.
fn glyph<'a>(p: &'a Page, s: &str, n: usize) -> (&'a TextLayout, &'a sprig_text::Glyph, &'a Line) {
    let t = p
        .result
        .texts
        .iter()
        .find(|t| t.content.text.as_str() == s)
        .expect("the text");
    let i = t
        .paragraph
        .glyphs
        .iter()
        .position(|g| g.cluster as usize == n)
        .expect("the glyph");
    let line = t
        .paragraph
        .lines
        .iter()
        .find(|l| l.glyphs.contains(&i))
        .expect("its line");
    (t, &t.paragraph.glyphs[i], line)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn sup_and_sub_raise_and_lower_their_text() {
    let p = page(
        r#"<div id="p">x<sup>2</sup> H<sub>2</sub>O</div>"#,
        CSS,
        fixed(400.0, 300.0),
    );
    let text = "x2 H2O";
    let (_, x, line) = glyph(&p, text, 0);
    assert!(close(x.y, line.baseline));
    // A third of the parent's font size up, a fifth down.
    let (_, sup, _) = glyph(&p, text, 1);
    assert!(
        close(sup.y, line.baseline - 16.0 / 3.0),
        "{} on {}",
        sup.y,
        line.baseline
    );
    let (_, sub, _) = glyph(&p, text, 4);
    assert!(
        close(sub.y, line.baseline + 16.0 / 5.0),
        "{} on {}",
        sub.y,
        line.baseline
    );
    assert!(sup.size < 16.0 && sub.size < 16.0, "smaller");
}

#[test]
fn lengths_and_percentages_raise_text_and_add_up_when_nested() {
    let p = page(
        r#"<div id="p">a<span id="l">b<span id="n">c</span></span><span id="q">d</span></div>"#,
        &format!("{CSS} #l {{ vertical-align: 4px }} #n {{ vertical-align: -1px }} #q {{ vertical-align: 50% }}"),
        fixed(400.0, 300.0),
    );
    let (_, _, line) = glyph(&p, "abcd", 0);
    let y = |n| glyph(&p, "abcd", n).1.y;
    assert!(close(y(1), line.baseline - 4.0));
    assert!(close(y(2), line.baseline - 3.0), "{} on {}", y(2), line.baseline);
    // Half its line height.
    assert!(close(y(3), line.baseline - 10.0));
    // The line makes room for what's raised.
    assert!(p.by_id("p").rect.h > 20.0);
}

#[test]
fn an_inline_box_in_the_middle_of_its_line() {
    let p = page(
        r#"<div id="p">ab <span id="b"></span> cd</div>"#,
        &format!("{CSS} #b {{ display: inline-block; width: 10px; height: 20px; vertical-align: middle }}"),
        fixed(400.0, 300.0),
    );
    let b = p.by_id("b").rect;
    let t = p.result.texts.iter().find(|t| t.content.has_boxes()).unwrap();
    let baseline = t.rect.y + t.paragraph.lines[0].baseline;
    // Its middle half an x-height (a quarter em) above the baseline.
    assert!(close(b.y + b.h / 2.0, baseline - 4.0), "{b:?} on {baseline}");
}

#[test]
fn text_top_and_text_bottom_line_boxes_up_with_the_font() {
    let p = page(
        r#"<div id="p">ab <span id="a"></span><span id="b"></span><span id="c"></span><span id="d"></span> cd</div>"#,
        &format!(
            "{CSS} span {{ display: inline-block; width: 10px }} #a, #c {{ height: 6px }} #b, #d {{ height: 9px }}
             #a, #b {{ vertical-align: text-top }} #c, #d {{ vertical-align: text-bottom }}"
        ),
        fixed(400.0, 300.0),
    );
    let r = |id| p.by_id(id).rect;
    let t = p.result.texts.iter().find(|t| t.content.has_boxes()).unwrap();
    let baseline = t.rect.y + t.paragraph.lines[0].baseline;
    assert!(
        close(r("a").y, r("b").y) && r("a").y < baseline - 9.0,
        "tops together, above the baseline"
    );
    assert!(
        close(r("c").bottom(), r("d").bottom()) && r("c").bottom() > baseline,
        "bottoms together, below it"
    );
}

#[test]
fn boxes_at_the_top_or_bottom_of_their_line() {
    let css = format!("{CSS} #b {{ display: inline-block; width: 10px; height: 60px }}");
    let plain = page(r#"<div id="p">ab cd</div>"#, CSS, fixed(400.0, 300.0));
    let flat = &plain.result.texts[0].paragraph.lines[0];
    let at = |align: &str| {
        page(
            r#"<div id="p">ab <span id="b"></span> cd</div>"#,
            &format!("{css} #b {{ vertical-align: {align} }}"),
            fixed(400.0, 300.0),
        )
    };
    let p = at("top");
    let (b, t) = (
        p.by_id("b").rect,
        p.result.texts.iter().find(|t| t.content.has_boxes()).unwrap(),
    );
    let line = &t.paragraph.lines[0];
    assert!(close(b.y, t.rect.y + line.top), "{b:?}");
    assert!(close(line.height, 60.0));
    // Grown down: the text stays where it was.
    assert!(close(line.baseline - line.top, flat.baseline - flat.top));
    let p = at("bottom");
    let (b, t) = (
        p.by_id("b").rect,
        p.result.texts.iter().find(|t| t.content.has_boxes()).unwrap(),
    );
    let line = &t.paragraph.lines[0];
    assert!(close(b.bottom(), t.rect.y + line.top + line.height), "{b:?}");
    // Grown up: the text moves down with the line's bottom.
    assert!(close(
        line.top + line.height - line.baseline,
        flat.top + flat.height - flat.baseline
    ));
}

#[test]
fn restyled_alignment_lays_out_as_fresh() {
    let html = r#"<div id="p">ab <span id="s">cd</span> <span id="b"></span> ef</div>"#;
    let css = format!("{CSS} #b {{ display: inline-block; width: 10px; height: 14px }}");
    let vp = fixed(400.0, 300.0);
    let (tree, atoms, base) = styled(html, &css, vp);
    let (_, _, up) = styled(
        html,
        &format!("{css} #s {{ vertical-align: super }} #b {{ vertical-align: middle }}"),
        vp,
    );
    let (_, _, edges) = styled(
        html,
        &format!("{css} #s {{ vertical-align: top }} #b {{ vertical-align: bottom; height: 40px }}"),
        vp,
    );
    let find = |id: &str| {
        let a = atoms.get(id).unwrap();
        tree.descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap()
    };
    let changed = [find("s"), find("b")];
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &base, &mut engine, vp, None);
    let (mut texts, mut moved) = (Vec::new(), Vec::new());
    for (f, styles) in [&up, &edges, &base, &edges, &up].into_iter().enumerate() {
        texts.clear();
        if let Some(new) = live.update(
            &tree,
            &atoms,
            styles,
            &mut engine,
            vp,
            &changed,
            &mut last,
            &mut moved,
            &mut texts,
        ) {
            live.recycle(std::mem::replace(&mut last, new));
        }
        moved.clear();
        let fresh = layout(&tree, &atoms, styles, &mut TextEngine::new(), vp);
        assert_same_layout(&last, &fresh, &format!("step {f}"));
    }
}
