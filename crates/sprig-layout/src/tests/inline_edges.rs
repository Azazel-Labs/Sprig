//! Inline elements' margins, borders and padding: room in the line before and after their text.

use super::*;

const CSS: &str = "body { margin: 0 } #p { font-size: 16px; line-height: 20px; width: 300px }";

/// The x of the glyph of byte `n` of the text leaf holding `s`.
fn x_at(p: &Page, s: &str, n: usize) -> f32 {
    let t = p
        .result
        .texts
        .iter()
        .find(|t| t.content.text.as_str() == s)
        .expect("the text");
    t.paragraph
        .glyphs
        .iter()
        .find(|g| g.cluster as usize == n)
        .expect("the glyph")
        .x
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn padding_borders_and_margins_move_the_text_after_them() {
    let html = r#"<div id="p">ab<span id="s">cd</span>ef</div>"#;
    let vp = fixed(400.0, 300.0);
    let plain = page(html, CSS, vp);
    let p = page(
        html,
        &format!("{CSS} #s {{ padding: 0 3px 0 4px; border: 2px solid red; margin: 0 5px 0 1px }}"),
        vp,
    );
    let x = |p: &Page, n| x_at(p, "abcdef", n);
    assert!(close(x(&p, 1), x(&plain, 1)));
    // Margin, border and padding at its start: 1 + 2 + 4.
    assert!(close(x(&p, 2), x(&plain, 2) + 7.0), "{} vs {}", x(&p, 2), x(&plain, 2));
    // And at its end: 3 + 2 + 5.
    assert!(close(x(&p, 4), x(&plain, 4) + 17.0), "{} vs {}", x(&p, 4), x(&plain, 4));
}

#[test]
fn nested_and_empty_elements_add_their_edges() {
    let vp = fixed(400.0, 300.0);
    let html = r#"<div id="p">a<span id="o"><b>bc</b></span><i></i>d</div>"#;
    let plain = page(html, CSS, vp);
    let p = page(
        html,
        &format!("{CSS} #o {{ padding: 0 2px }} b {{ margin: 0 3px }} i {{ padding-left: 4px }}"),
        vp,
    );
    let x = |p: &Page, n| x_at(p, "abcd", n);
    assert!(close(x(&p, 1), x(&plain, 1) + 5.0), "both start edges before b");
    assert!(
        close(x(&p, 3), x(&plain, 3) + 14.0),
        "{} vs {}: both end edges and the empty one's before d",
        x(&p, 3),
        x(&plain, 3)
    );
}

#[test]
fn edges_take_room_when_lines_wrap() {
    let html = r#"<div id="p">aaaa <span id="s">bbbb</span></div>"#;
    let vp = fixed(400.0, 300.0);
    let plain = page(html, CSS, vp);
    let w = plain.result.texts[0].paragraph.lines[0].width;
    let css = format!("{CSS} #p {{ width: {}px }}", w + 4.0);
    assert_eq!(page(html, &css, vp).result.texts[0].paragraph.lines.len(), 1);
    let p = page(html, &format!("{css} #s {{ padding-right: 10px }}"), vp);
    assert_eq!(p.result.texts[0].paragraph.lines.len(), 2);
}

#[test]
fn restyled_edges_lay_out_as_fresh() {
    let html = r#"<div id="p">ab <span id="s">cd</span> <span id="t">ef</span><br>gh</div>"#;
    let vp = fixed(400.0, 300.0);
    let (tree, atoms, base) = styled(html, CSS, vp);
    let (_, _, padded) = styled(
        html,
        &format!("{CSS} #s {{ padding: 0 6px }} #t {{ margin-right: 3em }}"),
        vp,
    );
    let (_, _, bordered) = styled(
        html,
        &format!("{CSS} #s {{ border-left: 4px solid red }} #t {{ padding-left: 1em }}"),
        vp,
    );
    let find = |id: &str| {
        let a = atoms.get(id).unwrap();
        tree.descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap()
    };
    let changed = [find("s"), find("t")];
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &base, &mut engine, vp, None);
    let (mut texts, mut moved) = (Vec::new(), Vec::new());
    for (f, styles) in [&padded, &bordered, &base, &bordered, &padded].into_iter().enumerate() {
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
