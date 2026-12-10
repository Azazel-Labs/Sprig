use super::*;

#[test]
fn text_that_moves_nothing_keeps_the_boxes() {
    let mut cells = String::new();
    for i in 0..8 {
        cells += &format!(r#"<span class="n" id="n{i}">{i}.00</span>"#);
    }
    let html = format!(
        r#"<div class="grid">{cells}</div><div class="fixed" id="f">label</div><p id="p">A paragraph</p>
        <div class="row"><span class="n" id="r">1.00</span><span>after</span></div>"#
    );
    let css = ".grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 2px 8px; padding: 8px }
        .n { text-align: right } .fixed { width: 120px } .row { display: flex; gap: 4px }";
    let vp = fixed(400.0, 300.0);
    let (mut tree, atoms, styles) = styled(&html, css, vp);
    let text = |tree: &Tree, id: &str| {
        let a = atoms.get(id).unwrap();
        let el = tree
            .descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap();
        tree.children(el).next().unwrap()
    };
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
    let mut texts = Vec::new();
    let mut moved = Vec::new();
    // Each change, whether it should move nothing, in order: the kept tree carries every one into the next.
    let changes = [
        // A leaf's first change is measured again: what it was asked is kept only from then on.
        ("n2", "2.01", false),
        ("n3", "3.01", false),
        ("n5", "5.01", false),
        ("n6", "6.01", false),
        ("f", "label!", false),
        ("p", "A paragraph!", false),
        ("r", "1.01", false),
        ("n2", "9.99", true),
        ("n3", "12345.67", true),
        ("n2", "a cell long enough to wrap onto more lines", false),
        ("n2", "3.00", false),
        ("n2", "4.00", true),
        // Wider than its column: the columns move, and aren't the fr share until it's gone.
        ("n5", "WWWWWWWWWWWWWWWWWWWW", false),
        ("n5", "5.00", false),
        ("n6", "6.50", true),
        ("f", "other", true),
        ("p", "Another paragraph", true),
        (
            "p",
            "A paragraph that is long enough to wrap onto a second line in this page",
            false,
        ),
        (
            "p",
            "And one more paragraph that is long enough to wrap onto a second line in this page",
            true,
        ),
        // A flex item's width is its text's.
        ("r", "22.00", false),
    ];
    for (id, text_now, kept) in changes {
        let t = text(&tree, id);
        let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
            panic!("text")
        };
        s.set(text_now);
        let before = live.built.as_ref().unwrap().kept;
        texts.clear();
        let new = live.update(
            &tree,
            &atoms,
            &styles,
            &mut engine,
            vp,
            &[t],
            &mut last,
            &mut moved,
            &mut texts,
        );
        let what = format!("{id} = {text_now:?}");
        assert_eq!(
            live.built.as_ref().unwrap().kept - before,
            kept as usize,
            "{what}: kept"
        );
        // What moves nothing is laid out again where it was, but for text a flex row places by its width. On
        // a page of a set height, what moves boxes reads out again in place only the boxes it moved.
        if kept && id != "r" {
            assert!(new.is_none(), "{what}: in place");
        }
        match new {
            Some(new) => live.recycle(std::mem::replace(&mut last, new)),
            None => {
                let changed = last.texts.iter().position(|x| x.content.text == text_now).unwrap();
                if kept && id != "r" {
                    assert_eq!(texts, [changed], "{what}: texts");
                    assert!(moved.is_empty(), "{what}: moved");
                } else {
                    assert!(texts.contains(&changed), "{what}: texts");
                }
            }
        }
        moved.clear();
        assert_same_layout(
            &last,
            &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
            &what,
        );
    }
}

/// A pass takes the texts that stay the same from the layout the last pass made, which keeps only where they
/// were to compare (see [`Held::Lent`]); a text whose lines change, or whose content does, is laid out afresh.
/// What it makes is what a fresh layout makes.
#[test]
fn texts_that_stay_the_same_are_handed_on() {
    let html = r#"<p>One</p><div class="row"><span id="a">Two</span><span>words</span></div>
        <p>Three is a longer paragraph of words that wraps onto more lines when narrow</p>"#;
    let css = ".row { display: flex; justify-content: space-between }";
    let (wide, narrow) = (fixed(600.0, 300.0), fixed(200.0, 300.0));
    let (mut tree, atoms, styles) = styled(html, css, wide);
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &styles, &mut engine, wide, None);
    let (mut moved, mut texts) = (Vec::new(), Vec::new());
    let mut step = |tree: &Tree, last: &mut LayoutResult, vp: Viewport, changed: &[NodeId], what: &str| {
        let new = live
            .update(
                tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                changed,
                last,
                &mut moved,
                &mut texts,
            )
            .unwrap_or_else(|| panic!("{what}: a pass"));
        assert_same_layout(&new, &layout(tree, &atoms, &styles, &mut TextEngine::new(), vp), what);
        let old = std::mem::replace(last, new);
        let lent: Vec<_> = old.texts.iter().map(|t| matches!(t.content, Held::Lent(_))).collect();
        for (a, b) in old.texts.iter().zip(&last.texts) {
            // A text lent on is the same one.
            if let Held::Lent(_) = a.content {
                assert!(Held::ptr_eq(&a.content, &b.content), "{what}: the same content");
                assert!(Held::ptr_eq(&a.paragraph, &b.paragraph), "{what}: the same paragraph");
            }
            assert!(
                !matches!(b.content, Held::Lent(_)),
                "{what}: nothing lent in the new layout"
            );
        }
        live.recycle(old);
        lent
    };
    // The texts that fit unbroken stay the same; the paragraph wraps differently.
    assert_eq!(step(&tree, &mut last, narrow, &[], "narrow"), [true, true, true, false]);
    assert_eq!(step(&tree, &mut last, wide, &[], "wide"), [true, true, true, false]);
    // A content that changed isn't the one before.
    let a = atoms.get("a").unwrap();
    let el = tree
        .descendants(tree.root())
        .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
        .unwrap();
    let t = tree.children(el).next().unwrap();
    let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
        panic!("text")
    };
    s.set("Twenty");
    assert_eq!(
        step(&tree, &mut last, narrow, &[t], "changed"),
        [true, false, true, false]
    );
}

/// Blocks whose width changes, and that the boxes in them stretch across, are laid out at the new width from
/// their elastic records wherever those hold, and as a fresh layout has them at every width: with text that
/// wraps when narrow, percentages, a flex row or a set width inside, and text changed after.
#[test]
fn resized_blocks_stretch_as_laid_out_afresh() {
    let mut cards = String::new();
    for i in 0..12 {
        cards += &format!(
            r#"<div class="card c{i}"><p class="label">Label {i}</p><p class="value" id="v{i}">{}</p><button>Open</button><div class="nest"><p>deep {i}</p></div></div>"#,
            i * 1234
        );
    }
    let html = format!(r#"<div class="grid">{cards}</div>"#);
    let base = ".grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; padding: 8px }
        .card { border: 1px solid; padding: 8px } .label { margin: 0; font-size: 11px }
        .value { margin: 2px 0 6px; font-size: 18px } button { padding: 2px 8px; border: 1px solid }
        .nest { margin: 4px 2px; padding: 3px }";
    let fixtures = [
        ("cards", ""),
        (
            "aligned",
            ".card { text-align: center } .value { text-align: right; margin: 10px 0 } .label { margin: 6px 0 }",
        ),
        ("percent padding", ".card { padding: 2% }"),
        ("percent margin", ".value { margin: 0 5% }"),
        ("flex row", ".nest { display: flex }"),
        ("set width", ".nest { width: 50px }"),
        ("wrapping", ".label { font-size: 24px }"),
    ];
    let widths = [800.0, 700.0, 800.0, 1200.0, 300.0, 120.0, 800.0, 650.0, 651.5];
    for (name, extra) in fixtures {
        let css = format!("{base} {extra}");
        let vp = |w| Viewport {
            width: w,
            height: 600.0,
            auto_height: true,
        };
        let (mut tree, atoms, styles) = styled(&html, &css, vp(widths[0]));
        let mut live = Layouter::default();
        let mut engine = TextEngine::new();
        live.layout(&tree, &atoms, &styles, &mut engine, vp(widths[0]), None);
        for &w in &widths[1..] {
            let got = live.layout(&tree, &atoms, &styles, &mut engine, vp(w), Some(&[]));
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp(w));
            assert_same_layout(&got, &fresh, &format!("{name} at {w}"));
        }
        let stretched = live.built.as_ref().unwrap().boxes.stretched;
        match name {
            "cards" | "aligned" | "wrapping" => assert!(stretched > 0, "{name}: none stretched"),
            "percent padding" | "percent margin" | "flex row" | "set width" => {
                assert_eq!(stretched, 0, "{name}: stretched")
            }
            _ => unreachable!(),
        }
        // New text after a resize, longer and shorter, then resized again.
        let a = atoms.get("v3").unwrap();
        let el = tree
            .descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap();
        let t = tree.children(el).next().unwrap();
        for (text, w) in [
            ("a much longer value than before", 651.5),
            ("1", 640.0),
            ("12,345", 800.0),
        ] {
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            s.set(text);
            let got = live.layout(&tree, &atoms, &styles, &mut engine, vp(651.5), Some(&[t]));
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp(651.5));
            assert_same_layout(&got, &fresh, &format!("{name}: {text:?}"));
            let got = live.layout(&tree, &atoms, &styles, &mut engine, vp(w), Some(&[]));
            let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp(w));
            assert_same_layout(&got, &fresh, &format!("{name}: {text:?} at {w}"));
        }
    }
}

/// A page of cards keeps a few styles for its boxes, not one each, and lays out as it did.
#[test]
fn cards_share_their_box_styles() {
    let mut cards = String::new();
    for i in 0..100 {
        cards += &format!(r#"<div class="card"><p class="label">L{i}</p><p class="value">{i}</p></div>"#);
    }
    let html = format!(r#"<div class="grid">{cards}</div>"#);
    let css = ".grid { display: grid; grid-template-columns: repeat(5, 1fr); gap: 8px }
        .card { padding: 8px; border: 1px solid } .label { margin: 0 } .value { margin: 2px 0 6px }";
    let vp = fixed(400.0, 300.0);
    let (tree, atoms, styles) = styled(&html, css, vp);
    let mut live = Layouter::default();
    let last = live.layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp, None);
    let distinct = live.built.as_ref().unwrap().boxes.distinct_styles();
    assert!(distinct < 16, "{distinct} styles");
    assert_same_layout(
        &last,
        &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
        "cards",
    );
}

/// A number that changes again within its envelope (on one line, as tall, and within its column) takes it
/// without its records being asked again; one outside it is measured again, and moves the boxes it must.
#[test]
fn numbers_within_their_envelope_keep_their_records() {
    let mut cells = String::new();
    for i in 0..8 {
        cells += &format!(r#"<span class="n" id="n{i}">{i}.00</span>"#);
    }
    let html = format!(r#"<div class="grid">{cells}</div><div class="wrap"><span id="w">1.00</span></div>"#);
    let css = ".grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 2px 8px; padding: 8px }
        .n { text-align: right } .wrap { width: 60px }";
    let vp = fixed(400.0, 300.0);
    let (mut tree, atoms, styles) = styled(&html, css, vp);
    let text = |tree: &Tree, id: &str| {
        let a = atoms.get(id).unwrap();
        let el = tree
            .descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap();
        tree.children(el).next().unwrap()
    };
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
    let (mut texts, mut moved) = (Vec::new(), Vec::new());
    // Each change, whether it moves nothing, and whether it's taken by the envelope.
    let changes = [
        // Measured again, then its records asked again: that leaves the envelope.
        ("n1", "1.25", false, false),
        ("n1", "1.50", true, false),
        ("n1", "17.75", true, true),
        ("n1", "3.5", true, true),
        ("n2", "2.50", false, false),
        ("n2", "2.75", true, false),
        // n2 moved the grid, asking n1 again: its envelope went with that.
        ("n1", "88.88", true, false),
        ("n1", "99.99", true, true),
        // Wider than its column: outside it, the columns move.
        ("n1", "WWWWWWWWWWWWWWWWWWWW", false, false),
        ("n1", "1.00", false, false),
        ("n1", "1.10", true, false),
        ("n1", "1.20", true, true),
        // Two lines: outside it, the grid is taller.
        ("n1", "a cell long enough to wrap onto more lines", false, false),
        ("n1", "1.30", false, false),
        ("n1", "1.40", true, false),
        ("n1", "1.50", true, true),
        // A box of a set width holding only text is the text's: not plain, so it has no envelope, and its
        // records are asked again.
        ("w", "2.00", false, false),
        ("w", "3.00", true, false),
        ("w", "4.5", true, false),
        ("w", "a line too long for it", false, false),
    ];
    for (id, text_now, kept, enveloped) in changes {
        let t = text(&tree, id);
        let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
            panic!("text")
        };
        s.set(text_now);
        let built = live.built.as_ref().unwrap();
        let before = (built.kept, built.enveloped);
        texts.clear();
        let new = live.update(
            &tree,
            &atoms,
            &styles,
            &mut engine,
            vp,
            &[t],
            &mut last,
            &mut moved,
            &mut texts,
        );
        let what = format!("{id} = {text_now:?}");
        let built = live.built.as_ref().unwrap();
        assert_eq!(built.kept - before.0, kept as usize, "{what}: kept");
        assert_eq!(built.enveloped - before.1, enveloped as usize, "{what}: enveloped");
        if kept {
            assert!(new.is_none(), "{what}: in place");
            assert!(moved.is_empty(), "{what}: moved");
        }
        if let Some(new) = new {
            live.recycle(std::mem::replace(&mut last, new));
        }
        moved.clear();
        assert_same_layout(
            &last,
            &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
            &what,
        );
    }
}

/// Text whose min-content width sprig-flow asks for alone (a grid's fr columns, a flex row's items) answers with
/// its widest word, and text changes that move it lay out as a fresh layout does: wider and narrower words,
/// one too wide for its column, and back.
#[test]
fn min_content_widths_follow_text_changes() {
    let html = r#"<div class="grid"><div class="card"><p id="g">a label</p><button>Open</button></div>
        <div class="card"><p>two words</p></div><div class="card"><p>three short words</p></div></div>
        <div class="row"><span id="f">some text here</span><span>and more</span></div>"#;
    let css = ".grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 4px }
        .card { padding: 4px; border: 1px solid } p { margin: 2px 0 6px }
        .row { display: flex; width: 120px } .row span { flex-shrink: 1 }";
    let vp = fixed(300.0, 400.0);
    let (mut tree, atoms, styles) = styled(html, css, vp);
    let text = |tree: &Tree, id: &str| {
        let a = atoms.get(id).unwrap();
        let el = tree
            .descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap();
        tree.children(el).next().unwrap()
    };
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
    let (mut texts, mut moved) = (Vec::new(), Vec::new());
    let changes = [
        ("g", "a much longer label"),
        ("g", "anextraordinarilylongwordforitscolumn"),
        ("g", "x"),
        ("g", "back to words"),
        ("f", "a"),
        ("f", "unbreakablewordsthatoverflowtherow"),
        ("f", "some text here"),
    ];
    for (id, text_now) in changes {
        let t = text(&tree, id);
        let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
            panic!("text")
        };
        s.set(text_now);
        texts.clear();
        let new = live.update(
            &tree,
            &atoms,
            &styles,
            &mut engine,
            vp,
            &[t],
            &mut last,
            &mut moved,
            &mut texts,
        );
        if let Some(new) = new {
            live.recycle(std::mem::replace(&mut last, new));
        }
        moved.clear();
        let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
        assert_same_layout(&last, &fresh, &format!("{id} = {text_now:?}"));
    }
}

/// Leaves are answered past sprig-flow's cache and take none: only the boxes holding others do, and a page of
/// cards and rows laid out again as its texts change lays out as a fresh one does.
#[test]
fn only_boxes_holding_others_take_a_cache() {
    let mut cards = String::new();
    for i in 0..12 {
        cards += &format!(
            r#"<div class="card"><p id="l{i}">L{i}</p><p class="n" id="n{i}">{i}.00</p><button>Open</button></div>"#
        );
    }
    let html = format!(
        r#"<div class="grid">{cards}</div><div class="row"><span id="a">left</span><span id="b">right</span></div>
        <div class="empty"></div>"#
    );
    let css = ".grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 4px }
        .card { padding: 4px; border: 1px solid } p { margin: 0 } .n { text-align: right }
        .row { display: flex; justify-content: space-between } .empty { height: 3px }";
    let vp = fixed(400.0, 300.0);
    let (mut tree, atoms, styles) = styled(&html, css, vp);
    let text = |tree: &Tree, id: &str| {
        let a = atoms.get(id).unwrap();
        let el = tree
            .descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap();
        tree.children(el).next().unwrap()
    };
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
    let taken = |live: &Layouter| live.built.as_ref().unwrap().boxes.caches_taken();
    let (caches, holders) = taken(&live);
    assert_eq!(caches, holders, "a cache for each box holding others");
    assert!(caches < live.built.as_ref().unwrap().boxes.len() / 2, "{caches} caches");
    let (mut texts, mut moved) = (Vec::new(), Vec::new());
    let changes = [
        ("n1", "1.25"),
        ("n1", "1.50"),
        ("n2", "a value long enough to wrap in its card"),
        ("n1", "17.75"),
        ("l3", "WWWWWWWWWWWWWWWWWWWWWWWWWWWW"),
        ("a", "a longer left side"),
        ("b", "r"),
        ("n2", "2.00"),
        ("l3", "L3"),
        ("n1", "1.00"),
    ];
    for (id, text_now) in changes {
        let t = text(&tree, id);
        let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
            panic!("text")
        };
        s.set(text_now);
        texts.clear();
        let new = live.update(
            &tree,
            &atoms,
            &styles,
            &mut engine,
            vp,
            &[t],
            &mut last,
            &mut moved,
            &mut texts,
        );
        if let Some(new) = new {
            live.recycle(std::mem::replace(&mut last, new));
        }
        moved.clear();
        let what = format!("{id} = {text_now:?}");
        let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
        assert_same_layout(&last, &fresh, &what);
        let (caches, holders) = taken(&live);
        assert!(caches <= holders, "{what}: {caches} caches, {holders} holders");
    }
}

/// A leaf's record keeps its answer in under half a layout output's room, and gives back the output it was made
/// from; an output with margins or out-of-flow boxes, which a leaf's layout doesn't give, isn't kept.
#[test]
fn records_keep_answers_small_and_whole() {
    use crate::boxes::Answer;
    use sprig_flow::{Baselines, CollapsibleMarginSet, LayoutOutput, Size};
    assert!(2 * size_of::<Answer>() < size_of::<LayoutOutput>());
    let output = LayoutOutput {
        size: Size {
            width: 31.5,
            height: 15.0,
        },
        baselines: Baselines::from_first(Some(12.0)),
        margins_can_collapse_through: true,
        ..LayoutOutput::HIDDEN
    };
    assert_eq!(Answer::of(&output).map(Answer::output), Some(output.clone()));
    let margined = LayoutOutput {
        top_margin: CollapsibleMarginSet::from_margin(4.0),
        ..output
    };
    assert!(Answer::of(&margined).is_none());
}
