//! Inline boxes: `inline-block`, `inline-flex` and `inline-grid` set in their line's text.

use super::*;

const CSS: &str = "body { margin: 0 } #p { font-size: 16px; line-height: 20px; width: 300px }";

impl Page {
    /// The text holding inline boxes, and each box glyph's place in the page: `(x, baseline)`.
    fn box_places(&self) -> (&TextLayout, Vec<(f32, f32)>) {
        let t = self
            .result
            .texts
            .iter()
            .find(|t| t.content.has_boxes())
            .expect("a text with inline boxes");
        let p = &t.paragraph;
        let mut places = Vec::new();
        for line in &p.lines {
            for g in &p.glyphs[line.glyphs.clone()] {
                if g.glyph == sprig_text::INLINE_BOX {
                    places.push((t.rect.x + t.shift(line) + g.x, t.rect.y + g.y));
                }
            }
        }
        (t, places)
    }

    fn text_of(&self, s: &str) -> &TextLayout {
        self.result.texts.iter().find(|t| t.content.text.as_str() == s).unwrap()
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn an_inline_block_sits_on_its_lines_baseline() {
    let p = page(
        r#"<div id="p">ab <span id="b"></span> cd</div>"#,
        &format!("{CSS} #b {{ display: inline-block; width: 40px; height: 30px; margin-left: 3px }}"),
        fixed(400.0, 300.0),
    );
    let b = p.by_id("b").rect;
    let (t, places) = p.box_places();
    assert_eq!(places.len(), 1);
    let (x, baseline) = places[0];
    assert_eq!((b.w, b.h), (40.0, 30.0));
    assert!(close(b.x, x + 3.0), "{b:?} at {x}");
    // With no lines in it, its bottom margin edge is its baseline.
    assert!(close(b.bottom(), baseline), "{b:?} on {baseline}");
    // Its line is as tall as it is, at least, and the text after it starts past it.
    assert!(p.by_id("p").rect.h >= 30.0);
    let cd = t.content.text.find("cd").unwrap() as u32;
    let line = &t.paragraph.lines[0];
    let after = t.paragraph.glyphs.iter().find(|g| g.cluster == cd).unwrap();
    assert!(t.rect.x + t.shift(line) + after.x >= b.right(), "{b:?}");
}

#[test]
fn an_inline_block_shrinks_to_fit_and_sits_on_its_last_line() {
    let css = format!("{CSS} #b {{ display: inline-block; padding: 5px; border: 2px solid }}");
    let p = page(
        r#"<div id="p">ab <span id="b">hello world</span> cd</div>"#,
        &css,
        fixed(400.0, 300.0),
    );
    let b = p.by_id("b");
    let inner = p.text_of("hello world");
    assert!(inner.paragraph.lines.len() == 1);
    // As wide as its text, with its padding and border.
    let width = inner.paragraph.lines[0].width;
    assert!(close(b.rect.w, width + 14.0), "{:?} for {width}", b.rect);
    let (_, places) = p.box_places();
    let last = inner.paragraph.lines.last().unwrap();
    assert!(
        close(inner.rect.y + last.baseline, places[0].1),
        "{} vs {}",
        inner.rect.y + last.baseline,
        places[0].1
    );

    // In a narrow line, it wraps its text to fit, and its last line is on the line it's in.
    let p = page(
        r#"<div id="p">ab <span id="b">hello world</span> cd</div>"#,
        &format!("{css} #p {{ width: 60px }}"),
        fixed(400.0, 300.0),
    );
    let b = p.by_id("b");
    let inner = p.text_of("hello world");
    assert_eq!(inner.paragraph.lines.len(), 2);
    assert!(b.rect.w <= 60.0, "{:?}", b.rect);
    let (_, places) = p.box_places();
    let last = inner.paragraph.lines.last().unwrap();
    assert!(close(inner.rect.y + last.baseline, places[0].1));
}

#[test]
fn lines_break_between_inline_boxes() {
    let p = page(
        r#"<div id="p"><span id="a"></span> <span id="b"></span> <span id="c"></span> <span id="d"></span></div>"#,
        &format!("{CSS} #p {{ width: 100px }} #p span {{ display: inline-block; width: 40px; height: 10px }}"),
        fixed(400.0, 300.0),
    );
    let r = |id| p.by_id(id).rect;
    assert!(close(r("a").y, r("b").y));
    assert!(r("c").y > r("b").y);
    assert!(close(r("c").x, r("a").x));
    assert!(close(r("c").y, r("d").y));
    assert!(r("b").x >= r("a").right());
}

#[test]
fn a_tall_inline_box_makes_its_line_tall() {
    let p = page(
        r#"<div id="p">ab <span id="b"></span><br>cd</div>"#,
        &format!("{CSS} #b {{ display: inline-block; width: 10px; height: 50px }}"),
        fixed(400.0, 300.0),
    );
    let (t, _) = p.box_places();
    let lines = &t.paragraph.lines;
    assert_eq!(lines.len(), 2);
    assert!(lines[0].height >= 50.0, "{lines:?}");
    assert!(p.by_id("b").rect.y >= t.rect.y - 0.01);
}

#[test]
fn inline_flex_and_grid_lay_out_their_items() {
    let p = page(
        r#"<div id="p">ab <span id="f"><i id="f1">x</i><i id="f2">y</i></span>
           <span id="g"><i id="g1">x</i><i id="g2">y</i></span></div>"#,
        &format!(
            "{CSS} #f {{ display: inline-flex; gap: 4px }} #g {{ display: inline-grid; grid-template-columns: 20px 20px }}"
        ),
        fixed(400.0, 300.0),
    );
    let r = |id| p.by_id(id).rect;
    assert!(close(r("f1").y, r("f2").y));
    assert!(close(r("f2").x, r("f1").right() + 4.0), "{:?} {:?}", r("f1"), r("f2"));
    assert!(close(r("g2").x, r("g1").x + 20.0));
    assert!(close(r("g").w, 40.0));
    assert!(r("g").x > r("f").right());
}

#[test]
fn boxes_sit_on_the_text_inside_their_items() {
    let p = page(
        r#"<div id="p">ab <span id="f">flex<i></i></span> <span id="b"><div>one</div><div>last</div></span>
           <span id="e"><div></div></span></div>"#,
        &format!(
            "{CSS} #f {{ display: inline-flex; align-items: center; gap: 4px; padding: 3px }}
             #f i {{ width: 6px; height: 6px }} #b {{ display: inline-block; padding: 4px }}
             #e {{ display: inline-block }} #e div {{ width: 8px; height: 12px }}"
        ),
        fixed(400.0, 300.0),
    );
    let (_, places) = p.box_places();
    let on = |text: &str| {
        let t = p.text_of(text);
        t.rect.y + t.paragraph.lines.last().unwrap().baseline
    };
    // An inline-flex on its first item with text, an inline-block on its last line.
    assert!(close(on("flex"), places[0].1), "{} vs {}", on("flex"), places[0].1);
    assert!(close(on("last"), places[1].1), "{} vs {}", on("last"), places[1].1);
    // One with no text sits on its bottom edge.
    assert!(close(p.by_id("e").rect.bottom(), places[2].1));

    // An inline-flex whose first item has no text sits on that item's bottom edge.
    let p = page(
        r#"<div id="p">ab <span id="f"><i id="i"></i>flex</span></div>"#,
        &format!("{CSS} #f {{ display: inline-flex; align-items: center }} #f i {{ width: 6px; height: 6px }}"),
        fixed(400.0, 300.0),
    );
    let (_, places) = p.box_places();
    assert!(close(p.by_id("i").rect.bottom(), places[0].1));
}

#[test]
fn an_inline_block_in_a_flex_row_is_a_flex_item() {
    let p = page(
        r#"<div id="p" style="display: flex"><span id="a">a</span><span id="b"></span></div>"#,
        &format!("{CSS} #b {{ display: inline-block; width: 20px; height: 10px }}"),
        fixed(400.0, 300.0),
    );
    assert!(p.result.texts.iter().all(|t| !t.content.has_boxes()));
    let b = p.by_id("b").rect;
    assert_eq!((b.w, b.h, b.y), (20.0, 10.0, 0.0));
    assert!(close(b.x, p.by_id("a").rect.right()));
}

/// Inline boxes restyled, and the text around them and in them changed, lay out as a fresh layout does.
#[test]
fn restyled_inline_boxes_lay_out_as_fresh() {
    let html = r#"<div id="p">ab <span id="b">in it</span> cd <span id="c"></span> ef</div>"#;
    let css = format!(
        "{CSS} #p {{ width: 120px }} #b {{ display: inline-block; padding: 2px }} #c {{ display: inline-block; width: 10px; height: 10px }}"
    );
    let vp = fixed(400.0, 300.0);
    let (mut tree, atoms, narrow) = styled(html, &css, vp);
    let (_, _, wide) = styled(html, &format!("{css} #c {{ width: 70px; height: 40px }}"), vp);
    let (_, _, flex) = styled(
        html,
        &format!("{css} #b {{ display: inline-flex; font-size: 30px }}"),
        vp,
    );
    let find = |tree: &Tree, id: &str| {
        let a = atoms.get(id).unwrap();
        tree.descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap()
    };
    let (b, c) = (find(&tree, "b"), find(&tree, "c"));
    let inner = tree.children(b).next().unwrap();
    let around = tree.children(find(&tree, "p")).next().unwrap();
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &narrow, &mut engine, vp, None);
    let (mut texts, mut moved) = (Vec::new(), Vec::new());
    let steps: [(&Styles, Option<(NodeId, &str)>); 7] = [
        (&wide, None),
        (&wide, Some((inner, "a longer text in it"))),
        (&narrow, None),
        (&narrow, Some((around, "ab ab ab ab ab "))),
        (&flex, None),
        (&flex, Some((inner, "x"))),
        (&narrow, None),
    ];
    for (f, (styles, new_text)) in steps.into_iter().enumerate() {
        let changed = match new_text {
            Some((n, s)) => {
                let NodeKind::Text(t) = &mut tree.get_mut(n).unwrap().kind else {
                    panic!("text")
                };
                t.set(s);
                vec![n]
            }
            None => vec![b, c],
        };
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

#[test]
fn replaced_elements_can_be_inline_boxes() {
    let p = page(
        r#"<div id="p">ab <svg id="s" width="20" height="10"></svg> <img id="i" width="12" height="14"> cd</div>"#,
        &format!("{CSS} #s {{ display: inline-block }} #i {{ display: inline }}"),
        fixed(400.0, 300.0),
    );
    let (_, places) = p.box_places();
    let (s, i) = (p.by_id("s").rect, p.by_id("i").rect);
    assert_eq!((s.w, s.h, i.w, i.h), (20.0, 10.0, 12.0, 14.0));
    assert!(close(s.bottom(), places[0].1) && close(i.bottom(), places[1].1));
    assert!(close(s.x, places[0].0) && close(i.x, places[1].0));
}
