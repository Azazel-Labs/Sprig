use super::*;

/// Grids of the shape [`boxes`] lays out without sprig-flow's grid layout come out as sprig-flow lays them out, to the
/// bit, and so do those of other shapes next to them, laid out afresh and as a resize lays them out again.
#[test]
fn uniform_grids_lay_out_as_sprig_flow_does() {
    let mut cards = String::new();
    for i in 0..11 {
        cards += &format!(
            r#"<div class="card c{i}"><p class="label">Label {i}</p><p class="value">{}</p><button>Open</button><div class="nest"><span>deep</span> <span>{i}</span></div></div>"#,
            i * 1234
        );
    }
    let mut numbers = String::new();
    for i in 0..23 {
        numbers += &format!(r#"<span class="n">{}.{:02}</span>"#, i * 37 % 1000, i * 7 % 100);
    }
    let mut words = String::new();
    for i in 0..7 {
        words += &format!("<p>some words that wrap {}</p>", "and more ".repeat(i));
    }
    let card_css = ".card { border: 1px solid; padding: 8px } .label { margin: 0; font-size: 11px }
        .value { margin: 2px 0 6px; font-size: 18px } button { padding: 2px 8px; border: 1px solid }
        .nest { margin: 4px 2px; padding: 3px }";
    let grid = |columns: &str, extra: &str| {
        format!(
            ".grid {{ display: grid; grid-template-columns: {columns}; gap: 8px; padding: 8px }} {card_css} {extra}"
        )
    };
    // Each page, and whether its grids all take the uniform path at some width.
    let pages: Vec<(&str, String, String, bool)> = vec![
        (
            "cards",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(4, 1fr)", ""),
            true,
        ),
        (
            "numbers",
            format!(r#"<div class="grid">{numbers}</div>"#),
            ".grid { display: grid; grid-template-columns: repeat(6, 1fr); gap: 2px 8px; padding: 8px;
                font-size: 12px } .n { text-align: right }"
                .into(),
            true,
        ),
        (
            "fixed",
            format!(r#"<div class="grid">{words}</div>"#),
            grid("repeat(5, 40px)", "p { margin: 0 }"),
            true,
        ),
        (
            "singles",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("2fr 2fr 2fr", ""),
            true,
        ),
        (
            "repeats",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(2, 1fr 1fr) 1fr", ""),
            true,
        ),
        (
            "wrapping",
            format!(r#"<div class="grid">{words}</div>"#),
            grid("repeat(3, 1fr)", "p { margin: 0 }"),
            true,
        ),
        (
            "percent",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid(
                "repeat(3, 1fr)",
                ".grid { padding: 3% 1%; border: 2px solid } .card { padding: 2% }",
            ),
            true,
        ),
        (
            "nested",
            format!(r#"<div class="grid"><div class="grid">{numbers}</div>{cards}</div>"#),
            grid("repeat(2, 1fr)", ""),
            true,
        ),
        (
            "flex inside",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, 1fr)", ".nest { display: flex; flex-wrap: wrap; gap: 30px }"),
            true,
        ),
        (
            "baseline",
            format!(r#"<div class="row"><span>Text</span><div class="grid">{cards}</div><span>more</span></div>"#),
            grid(
                "repeat(2, 1fr)",
                ".row { display: flex; align-items: baseline } .row > .grid { width: 70% }",
            ),
            true,
        ),
        // Uniform where the cards fit their shares, and sprig-flow's where they don't.
        (
            "too wide",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(8, 1fr)", ""),
            true,
        ),
        // Shapes it leaves to sprig-flow.
        (
            "span",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, 1fr)", ".c0 { grid-column: span 2 }"),
            false,
        ),
        (
            "margin",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, 1fr)", ".card { margin: 3px }"),
            false,
        ),
        // Not a box at all, and no item.
        (
            "hidden",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, 1fr)", ".c1 { display: none }"),
            true,
        ),
        (
            "positioned",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid(
                "repeat(3, 1fr)",
                ".grid { position: relative } .c1 { position: absolute; top: 3px }",
            ),
            false,
        ),
        // Each card holds what's positioned inside it, so nothing goes up through the items.
        (
            "positioned inside",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid(
                "repeat(3, 1fr)",
                ".card { position: relative } .label { position: absolute; left: 4px }",
            ),
            true,
        ),
        // The cards are static, so the labels go up through them to the page.
        (
            "positioned through",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, 1fr)", ".label { position: absolute; left: 4px }"),
            false,
        ),
        (
            "centered",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, 1fr)", ".grid { align-items: center }"),
            false,
        ),
        (
            "tall",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, 1fr)", ".grid { min-height: 900px }"),
            false,
        ),
        (
            "set height",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, 1fr)", ".grid { height: 300px }"),
            false,
        ),
        (
            "rows",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, 1fr)", ".grid { grid-template-rows: 40px 60px }"),
            false,
        ),
        (
            "auto rows",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, 1fr)", ".grid { grid-auto-rows: 30px minmax(50px, auto) }"),
            false,
        ),
        (
            "mixed",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("1fr 2fr 1fr", ""),
            false,
        ),
        (
            "auto columns",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, auto)", ""),
            false,
        ),
        // Given its own height and the width flex works out.
        (
            "in a flex row",
            format!(r#"<div class="row"><div class="grid">{cards}</div></div>"#),
            grid("repeat(3, 1fr)", ".row { display: flex }"),
            true,
        ),
        (
            "stretched",
            format!(r#"<div class="row"><div class="grid">{cards}</div></div>"#),
            grid(
                "repeat(3, 1fr)",
                ".row { display: flex; flex-direction: column; height: 2000px } .grid { flex-grow: 1 }",
            ),
            false,
        ),
        (
            "scrolling",
            format!(r#"<div class="grid">{cards}</div>"#),
            grid("repeat(3, 1fr)", ".card { overflow: hidden }"),
            false,
        ),
    ];
    let widths = [800.0, 420.0, 300.0, 120.0, 61.5, 1000.0];
    let vp = |w| Viewport {
        width: w,
        height: 600.0,
        auto_height: true,
    };
    let strict = |a: &LayoutResult, b: &LayoutResult, what: &str| {
        assert_same_layout(a, b, what);
        for (x, y) in a.boxes.iter().zip(&b.boxes) {
            assert_eq!(x.rect, y.rect, "{what}: {:?}", x.node);
        }
    };
    for (name, html, css, uniform) in &pages {
        let (tree, atoms, styles) = styled(html, css, vp(widths[0]));
        let mut engine = TextEngine::new();
        let mut live = Layouter::default();
        let mut used = 0;
        for (step, &w) in widths.iter().enumerate() {
            let what = format!("{name} at {w}");
            let mut fresh = Layouter::default();
            let fast = fresh.layout(&tree, &atoms, &styles, &mut engine, vp(w), None);
            used += fresh.built.as_ref().unwrap().boxes.uniform_grids;
            let mut reference = Layouter {
                plain_grid: true,
                ..Default::default()
            };
            let plain = reference.layout(&tree, &atoms, &styles, &mut engine, vp(w), None);
            assert_eq!(reference.built.as_ref().unwrap().boxes.uniform_grids, 0, "{what}");
            // As sprig-flow lays them out, but for its rounding: items laid out once as their rows are sized
            // add up their heights in another order, and sprig-flow can stretch a row by the last bit of a
            // height it was given. Laid out again after a resize, it's exactly as a fresh layout has it.
            assert_same_layout(&fast, &plain, &what);
            let again = live.layout(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp(w),
                (step > 0).then_some(&[][..]),
            );
            strict(&again, &fast, &format!("{what}, resized"));
        }
        assert_eq!(used > 0, *uniform, "{name}: uniform grids laid out");
    }
}

#[test]
fn flex_rows_of_text_lay_out_as_flex_containers() {
    // Labels that fit: sprig-flow sizes a fit-content flex container at its max-content width even when that
    // overflows, where CSS (and Sprig, see the next test) wraps the text.
    let short = r#"<div class="blk"><div class="b">OK</div><div class="b">Save</div><button>Button</button></div>
        <div class="grid"><div class="b">OK</div><div class="b">Wide label</div></div>
        <div class="row"><div class="b">OK</div><div class="b">Label</div></div>
        <div class="abs"><div class="b">positioned</div></div>"#;
    // Percentage widths only in a block: in a grid or flex parent, sprig-flow sizes a flex container's height from
    // its text wrapped at its min-content width, not at the width it gets (as CSS does, and Sprig).
    let block = r#"<div class="blk"><div class="b">OK</div><div class="b">Save changes</div>
        <div class="b">a much longer label that wraps across several lines</div><button>Button</button></div>"#;
    let html = r#"<div class="blk"><div class="b">OK</div><div class="b">Save changes</div>
        <div class="b">a much longer label that wraps across several lines</div>
        <div class="b">supercalifragilisticexpialidocious</div><button>Button</button></div>
        <div class="grid"><div class="b">OK</div><div class="b">a longer label that wraps</div></div>
        <div class="row"><div class="b">OK</div><div class="b">a much longer label that wraps across lines</div>
        </div><div class="abs"><div class="b">positioned label</div></div>"#;
    let base = ".blk { width: 160px } .grid { display: grid; grid-template-columns: 70px 1fr; width: 200px }
        .row { display: flex; width: 180px; align-items: flex-start } .abs { position: relative; height: 40px }
        .abs .b { position: absolute; left: 3px; top: 2px }";
    let aligns = [
        "",
        "align-items: center",
        "align-items: flex-end",
        "align-items: start",
        "align-items: stretch",
    ];
    let justifies = [
        "",
        "justify-content: center",
        "justify-content: flex-end",
        "justify-content: end",
    ];
    let sizes = [
        "",
        "width: fit-content",
        "width: 120px; height: 40px",
        "width: 20px; height: 8px",
        "min-width: 150px",
        "max-width: 40px",
        "width: 50%",
    ];
    let extras = [
        "",
        "padding: 1px 6px; border: 1px solid",
        "white-space: nowrap",
        "text-align: center; padding: 3px",
        "font-size: 20px; line-height: 1.5",
    ];
    let mut engine = TextEngine::new();
    for align in aligns {
        for justify in justifies {
            for size in sizes {
                for extra in extras {
                    let b = format!("display: flex; {align}; {justify}; {size}; {extra}");
                    let css = format!("{base} .b {{ {b} }} button {{ {align}; {justify}; {size}; {extra} }}");
                    let page = match size {
                        s if s.contains("fit-content") => short,
                        s if s.contains('%') => block,
                        _ => html,
                    };
                    let [fast, plain] = fast_and_plain(page, &css, fixed(400.0, 600.0), &mut engine);
                    assert_same_layout(&fast, &plain, &b);
                }
            }
        }
    }
}

#[test]
fn fit_content_labels_wrap_in_the_space_they_have() {
    let p = page(
        r#"<div id="w"><div id="a">a much longer label that wraps across several lines</div>
        <button id="b">a much longer button label that wraps</button></div>"#,
        "#w { width: 160px } #a { display: flex; width: fit-content; justify-content: center }",
        fixed(400.0, 300.0),
    );
    let a = p.by_id("a");
    assert_eq!(a.rect.w, 160.0);
    let text = &p.result.texts[p
        .result
        .children(a)
        .iter()
        .find_map(|i| match i {
            Item::Text(t) => Some(*t),
            Item::Box(_) => None,
        })
        .unwrap()];
    assert_eq!(text.rect.w, 160.0);
    assert!(text.paragraph.lines.len() > 1);
    // A button's label wraps too, the button as wide as its container.
    let b = p.by_id("b");
    assert_eq!(b.rect.w, 160.0);
    assert!(p.result.texts.last().unwrap().paragraph.lines.len() > 1);
}
