use super::*;

/// On a page of automatic height, texts that move boxes read out again in place only what they moved, as on
/// a page of a set height, while none of it was the page's bottom: the page grows to a new bottom, and a
/// text that was the bottom lays the page out again.
#[test]
fn texts_that_move_boxes_keep_an_automatic_page() {
    let html = r#"<div class="row"><span id="l">label</span><span id="v">1.00</span></div>
        <div class="tiny"><span id="o">short</span></div><div class="far"></div><p id="end">end</p>"#;
    let css = "body { margin: 8px } .row { display: flex; justify-content: space-between; height: 20px; width: 200px }
        .tiny { height: 10px; width: 80px } .far { position: absolute; top: 400px; height: 10px; width: 10px }";
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: true,
    };
    let (mut tree, atoms, styles) = styled(html, css, vp);
    let text = |tree: &Tree, id: &str| {
        let a = atoms.get(id).unwrap();
        let el = tree
            .descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap();
        tree.children(el).next().unwrap()
    };
    let words = |n: usize| vec!["word"; n].join(" ");
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
    // The positioned box is the page's bottom.
    let page = last.size.1;
    assert!(page >= 410.0, "{page}");
    let mut texts = Vec::new();
    let mut moved = Vec::new();
    // Each change, and whether it's read out in place.
    let changes = [
        ("v", "123.45".to_string(), true),
        ("l", "a longer label".to_string(), true),
        // Overflowing its box, above the box that's the page's bottom.
        ("o", words(10), true),
        // Past it: the page grows.
        ("o", words(120), true),
        // What was the bottom isn't any more: the page is laid out again.
        ("o", "short".to_string(), false),
        ("v", "9.99".to_string(), true),
    ];
    for (id, text_now, in_place) in changes {
        let t = text(&tree, id);
        let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
            panic!("text")
        };
        s.set(&text_now);
        texts.clear();
        moved.clear();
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
        assert_eq!(new.is_none(), in_place, "{what}: in place");
        if let Some(new) = new {
            live.recycle(std::mem::replace(&mut last, new));
        }
        assert_same_layout(
            &last,
            &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
            &what,
        );
        if text_now == words(120) {
            assert!(last.size.1 > page, "{what}: {:?}", last.size);
        }
    }
    assert_eq!(last.size.1, page);
}

/// What a box that clips its overflow holds doesn't reach a page of automatic height's bottom, as a browser's
/// page doesn't scroll to it. The root element's and the body's overflow is the viewport's, and clips nothing.
/// Texts in a scroll container read out in place, and leave the page as it was.
#[test]
fn clipped_content_stays_off_an_automatic_page() {
    let html = r#"<div class="list"><div class="tall"><span id="t">text</span></div></div>
        <div class="short"><div class="over"></div></div>"#;
    let css = "body { margin: 0; overflow-x: hidden } .list { height: 100px; overflow-y: scroll }
        .tall { height: 5000px } .short { height: 20px } .over { height: 60px }";
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: true,
    };
    let (mut tree, atoms, styles) = styled(html, css, vp);
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
    // The list's 100, the short box's 20 and what overflows it, 40 more: the body clips none of it.
    assert_eq!(last.size.1, 160.0);
    let a = atoms.get("t").unwrap();
    let el = tree
        .descendants(tree.root())
        .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
        .unwrap();
    let t = tree.children(el).next().unwrap();
    let (mut moved, mut texts) = (Vec::new(), Vec::new());
    for text_now in [
        "a longer text",
        "short",
        "words enough to wrap onto more lines in the list's rows",
    ] {
        let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
            panic!("text")
        };
        s.set(text_now);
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
        assert!(new.is_none(), "{text_now:?}: in place");
        assert_same_layout(
            &last,
            &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
            text_now,
        );
        assert_eq!(last.size.1, 160.0);
    }
}

#[test]
fn text_that_keeps_changing_lays_out_as_fresh() {
    // Numbers that count, laid out afresh into the paragraphs their last values left: every frame is the frame
    // laid out from scratch, wrapping or not, in a block, a grid cell or a flex row.
    let html = r#"<div class="grid"><span id="a">0</span><span id="b">x</span></div>
        <p id="p">0</p><div class="row"><span id="r">0</span><span>after</span></div>"#;
    let css = ".grid { display: grid; grid-template-columns: repeat(2, 1fr) } #a { text-align: right }
        p { width: 60px } .row { display: flex; gap: 4px }";
    let vp = fixed(300.0, 200.0);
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
    let mut texts = Vec::new();
    let mut moved = Vec::new();
    for i in 0..24u32 {
        for id in ["a", "p", "r"] {
            let t = text(&tree, id);
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            // Now and then, words enough to wrap in the paragraph.
            *s = if i % 5 == 4 {
                format!("{i} and then some more words").into()
            } else {
                format!("{}.{:02}", i * 7, i * 13 % 100).into()
            };
            texts.clear();
            if let Some(new) = live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &[t],
                &mut last,
                &mut moved,
                &mut texts,
            ) {
                live.recycle(std::mem::replace(&mut last, new));
            }
            assert_same_layout(
                &last,
                &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
                &format!("{id} at {i}"),
            );
        }
    }
}

#[test]
fn boxes_of_a_fixed_size_lay_out_alone() {
    // Rows placed absolutely, of a set height or fixed by their insets, whose text changes width: each change
    // lays out its row alone, and every frame is the frame laid out from scratch. A row of automatic height,
    // and one whose text wraps past its height, are laid out with the rest.
    let html = r#"<div class="list">
        <div class="row" id="r0"><span id="a">0</span><span>right</span></div>
        <div class="row" id="r1" style="top: 24px"><span id="b">0</span><div class="pin"><b id="c">0</b></div></div>
        <div class="inset"><span id="d">0</span></div>
        <div class="auto"><span id="e">0</span></div>
    </div>"#;
    let css = ".list { position: relative; height: 200px; margin: 3px }
        .row { position: absolute; top: 0; left: 0; right: 0; height: 24px; display: flex;
               justify-content: space-between; padding: 2px; box-sizing: border-box }
        .pin { position: absolute; right: 4px; top: 2px }
        .inset { position: absolute; top: 60px; bottom: 100px; left: 10px; right: 50%; display: flex }
        .auto { position: absolute; top: 120px; left: 0; width: 80px }";
    let vp = fixed(300.0, 240.0);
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
    let mut texts = Vec::new();
    let mut moved = Vec::new();
    let alone = |live: &Layouter| live.built.as_ref().unwrap().boxes.alone;
    // Only texts change, on a page of a set height: each update reads out again only what it moved.
    let mut in_place = 0;
    for i in 0..16u32 {
        for id in ["a", "b", "c", "d", "e"] {
            let t = text(&tree, id);
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            *s = if i % 5 == 4 {
                format!("{i} and words enough to wrap in a narrow box").into()
            } else {
                "1".repeat(i as usize % 7 + 1).into()
            };
            let before = alone(&live);
            texts.clear();
            match live.update(
                &tree,
                &atoms,
                &styles,
                &mut engine,
                vp,
                &[t],
                &mut last,
                &mut moved,
                &mut texts,
            ) {
                Some(new) => live.recycle(std::mem::replace(&mut last, new)),
                None => in_place += 1,
            }
            assert_same_layout(
                &last,
                &layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp),
                &format!("{id} at {i}"),
            );
            if id == "e" {
                assert_eq!(alone(&live), before, "a box of automatic height lays out with the rest");
            }
        }
    }
    assert!(alone(&live) >= 40, "rows laid out alone: {}", alone(&live));
    assert_eq!(in_place, 80, "read out in place");
}
