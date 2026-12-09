use super::*;

/// A table of numbers that all change at once is laid out again in place, every one within its envelope as
/// tall as it was, as a fresh layout does: each in the lane once it's been measured once since it took its
/// first new text. One that leaves its envelope, or isn't plain, takes the rest with it the usual way.
#[test]
fn number_tables_take_the_lane() {
    let mut html = String::from(r#"<div class="grid">"#);
    for i in 0..12 {
        html.push_str(&format!(r#"<span id="n{i}">{i}.00</span>"#));
    }
    html.push_str("</div>");
    let css = ".grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 4px } span { text-align: right }";
    let vp = fixed(400.0, 300.0);
    let (mut tree, atoms, styles) = styled(&html, css, vp);
    let nodes: Vec<NodeId> = (0..12)
        .map(|i| {
            let a = atoms.get(&format!("n{i}")).unwrap();
            let el = tree
                .descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            tree.children(el).next().unwrap()
        })
        .collect();
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
    let (mut texts, mut moved) = (Vec::new(), Vec::new());
    // Each frame's texts (a number each, `{}` the cell's index), how many cells change, and how many take the
    // lane.
    let frames: [(&str, usize, usize); 12] = [
        ("{}.25", 12, 0),
        ("{}.50", 12, 0),
        ("{}.75", 12, 12),
        ("1{}.5", 12, 12),
        // Two lines in a cell: the grid is taller.
        ("{} a cell long enough to wrap onto more lines", 12, 0),
        ("{}.00", 12, 0),
        ("{}.10", 12, 0),
        ("{}.20", 12, 12),
        // One that leaves the lane, the rest as it left them: they take their texts back.
        ("{} a cell long enough to wrap onto more lines", 1, 0),
        ("{}.30", 12, 0),
        ("{}.40", 12, 0),
        ("{}.45", 12, 12),
    ];
    let mut changed = nodes.clone();
    let mut was_laned = 0;
    for (f, (pattern, cells, laned)) in frames.into_iter().enumerate() {
        changed.truncate(cells);
        changed.extend_from_slice(&nodes[changed.len()..cells]);
        for (i, &t) in changed.iter().enumerate() {
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            s.set(&pattern.replace("{}", &i.to_string()));
        }
        let before = live.built.as_ref().unwrap().laned;
        let planned = live.lane.planned;
        texts.clear();
        let new = live.update(
            &tree,
            &atoms,
            &styles,
            &mut engine,
            vp,
            &changed,
            &mut last,
            &mut moved,
            &mut texts,
        );
        let what = format!("frame {f}: {pattern:?}");
        assert_eq!(live.built.as_ref().unwrap().laned - before, laned, "{what}");
        // Taken as the frame before took the same, the lane finds nothing again.
        let again = if laned > 0 && was_laned == changed.len() {
            laned
        } else {
            0
        };
        assert_eq!(live.lane.planned - planned, again, "{what}");
        was_laned = laned;
        if laned > 0 {
            assert!(new.is_none(), "{what}");
            assert_eq!(texts.len(), changed.len(), "{what}");
        }
        if let Some(new) = new {
            live.recycle(std::mem::replace(&mut last, new));
        }
        moved.clear();
        let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
        assert_same_layout(&last, &fresh, &what);
        for (a, b) in last.texts.iter().zip(&fresh.texts) {
            assert_eq!(a.content.text, b.content.text, "{what}");
            assert_eq!(a.content.runs, b.content.runs, "{what}");
        }
    }
    // Resized after the lane: the boxes holding what it laid out stretch as they hold now.
    for w in [300.0, 120.0, 520.0, 60.0, 400.0] {
        let got = live.layout(&tree, &atoms, &styles, &mut engine, fixed(w, 300.0), Some(&[]));
        let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), fixed(w, 300.0));
        assert_same_layout(&got, &fresh, &format!("resized to {w}"));
    }
    // Laid out whole after the lane, one text changed, with no layout to take the leaves' texts back from:
    // built again, the rest as they were, as a fresh layout is.
    let NodeKind::Text(s) = &mut tree.get_mut(nodes[0]).unwrap().kind else {
        panic!("text")
    };
    s.set("0.50");
    let whole = live.layout(&tree, &atoms, &styles, &mut engine, vp, Some(&nodes[..1]));
    let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
    assert_same_layout(&whole, &fresh, "laid out whole");
    for (a, b) in whole.texts.iter().zip(&fresh.texts) {
        assert_eq!(a.content.text, b.content.text, "laid out whole");
    }
}

/// The same texts changing frame after frame are taken by the lane where it found them the frame before,
/// and lay out as a fresh layout does, with restyles, resizes, other texts changing and a text leaving the
/// lane between them: each makes the lane find where its texts go again.
#[test]
fn lane_plans_hold_only_while_nothing_else_changes() {
    let mut html = String::from(r#"<div class="grid">"#);
    for i in 0..12 {
        html.push_str(&format!(r#"<span id="n{i}">{i}.00</span>"#));
    }
    html.push_str("</div>");
    let css = ".grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 4px } span { text-align: right }";
    let vp = fixed(400.0, 300.0);
    let (mut tree, atoms, plain) = styled(&html, css, vp);
    // The same page styled otherwise: its first number padded, and every number spaced out.
    let css2 = format!("{css} #n0 {{ padding-left: 6px }} span {{ letter-spacing: 1px }}");
    let (_, _, padded) = styled(&html, &css2, vp);
    let els: Vec<NodeId> = (0..12)
        .map(|i| {
            let a = atoms.get(&format!("n{i}")).unwrap();
            tree.descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap()
        })
        .collect();
    let nodes: Vec<NodeId> = els.iter().map(|&el| tree.children(el).next().unwrap()).collect();
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &plain, &mut engine, vp, None);
    let (mut texts, mut moved) = (Vec::new(), Vec::new());
    enum Step {
        /// The first so many numbers change, to `{}.` and these digits.
        Numbers(usize, &'static str),
        /// The first number's element is restyled, padded or not.
        Restyle(bool),
        /// Laid out at another width, then this one again.
        Resize(f32),
    }
    use Step::*;
    let steps = [
        Numbers(12, "25"),
        Numbers(12, "50"),
        Numbers(12, "75"),
        Numbers(12, "80"),
        Numbers(12, "85"),
        Numbers(6, "90"),
        Numbers(6, "95"),
        Numbers(6, "10"),
        Numbers(12, "15"),
        Numbers(12, "20"),
        Numbers(12, "30"),
        Restyle(true),
        Numbers(12, "35"),
        Numbers(12, "40"),
        Numbers(12, "45"),
        Numbers(12, "55"),
        Resize(250.0),
        Numbers(12, "60"),
        Numbers(12, "65"),
        Numbers(12, "70"),
        Numbers(12, "71"),
        // One too long for its cell: none is taken.
        Numbers(1, "00 far too long for one cell of the grid"),
        Numbers(12, "72"),
        Numbers(12, "73"),
        Numbers(12, "74"),
        Numbers(12, "76"),
        Restyle(false),
        Numbers(12, "77"),
        Numbers(12, "78"),
        Numbers(12, "79"),
        Numbers(12, "81"),
    ];
    let (mut styles, mut was) = (&plain, Vec::<NodeId>::new());
    for (f, step) in steps.into_iter().enumerate() {
        let what = format!("step {f}");
        let (laned, planned) = (live.built.as_ref().unwrap().laned, live.lane.planned);
        let changed: Vec<NodeId> = match step {
            Numbers(cells, digits) => {
                for (i, &t) in nodes[..cells].iter().enumerate() {
                    let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                        panic!("text")
                    };
                    s.set(&format!("{i}.{digits}"));
                }
                nodes[..cells].to_vec()
            }
            Restyle(padded_now) => {
                styles = if padded_now { &padded } else { &plain };
                els.clone()
            }
            Resize(w) => {
                let other = live.layout(&tree, &atoms, styles, &mut engine, fixed(w, 300.0), Some(&[]));
                let fresh = layout(&tree, &atoms, styles, &mut TextEngine::new(), fixed(w, 300.0));
                assert_same_layout(&other, &fresh, &what);
                live.recycle(std::mem::replace(&mut last, other));
                was.clear();
                Vec::new()
            }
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
        let laned = live.built.as_ref().unwrap().laned - laned;
        let planned = live.lane.planned - planned;
        // Where the texts go is known only when the step before took the same and nothing else was done.
        assert!(laned == 0 || laned == changed.len(), "{what}");
        assert_eq!(planned, if laned > 0 && was == changed { laned } else { 0 }, "{what}");
        was = if laned > 0 { changed } else { Vec::new() };
        let fresh = layout(&tree, &atoms, styles, &mut TextEngine::new(), vp);
        assert_same_layout(&last, &fresh, &what);
        for (a, b) in last.texts.iter().zip(&fresh.texts) {
            assert_eq!(a.content.text, b.content.text, "{what}");
            assert_eq!(a.content.runs, b.content.runs, "{what}");
        }
    }
    assert!(live.lane.planned >= 12 * 6, "planned {}", live.lane.planned);
}

/// Cards whose values the lane takes, longer than they were, are then resized as a fresh layout has them,
/// wider and narrower, down to widths the old values fit at but the new ones wrap at.
#[test]
fn lane_texts_resize_as_laid_out_afresh() {
    let mut html = String::from(r#"<div class="grid">"#);
    for i in 0..4 {
        html.push_str(&format!(r#"<div class="card"><p id="v{i}">1 {i}</p></div>"#));
    }
    html.push_str("</div>");
    let css = ".grid { display: flex; flex-direction: column; padding: 4px }
        .card { border: 1px solid; padding: 4px } p { margin: 0 }";
    let vp = fixed(400.0, 300.0);
    let (mut tree, atoms, styles) = styled(&html, css, vp);
    let nodes: Vec<NodeId> = (0..4)
        .map(|i| {
            let a = atoms.get(&format!("v{i}")).unwrap();
            let el = tree
                .descendants(tree.root())
                .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            tree.children(el).next().unwrap()
        })
        .collect();
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
    let (mut texts, mut moved) = (Vec::new(), Vec::new());
    for pattern in ["2 {}", "3 {}", "4 {}", "123456 7890{}"] {
        for (i, &t) in nodes.iter().enumerate() {
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            s.set(&pattern.replace("{}", &i.to_string()));
        }
        if let Some(new) = live.update(
            &tree,
            &atoms,
            &styles,
            &mut engine,
            vp,
            &nodes,
            &mut last,
            &mut moved,
            &mut texts,
        ) {
            live.recycle(std::mem::replace(&mut last, new));
        }
        moved.clear();
        texts.clear();
    }
    assert!(live.built.as_ref().unwrap().laned >= 8, "the lane took them");
    for w in [200.0, 400.0, 70.0, 300.0, 50.0] {
        let got = live.layout(&tree, &atoms, &styles, &mut engine, fixed(w, 300.0), Some(&[]));
        let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), fixed(w, 300.0));
        assert_same_layout(&got, &fresh, &format!("resized to {w}"));
    }
    assert!(live.built.as_ref().unwrap().boxes.stretched > 0, "none stretched");
}

/// Text whose characters alone change, in a leaf of that one text node, takes them without its run being read
/// again, and lays out as a fresh layout does; text a white-space rule would change, or a leaf of more than
/// one node, is read again as before.
#[test]
fn many_texts_lay_out_on_threads_as_on_one() {
    let numbers = 700;
    let html: String = (0..numbers).map(|i| format!("<span>{i}.00</span>")).collect();
    let html = format!(r#"<div class="grid">{html}</div>"#);
    let css = ".grid { display: grid; grid-template-columns: repeat(7, 1fr); gap: 4px } span { text-align: right }";
    let vp = fixed(700.0, 3000.0);
    let (mut tree, atoms, styles) = styled(&html, css, vp);
    let spans: Vec<NodeId> = tree
        .descendants(tree.root())
        .filter(|&n| matches!(tree.node(n).kind, NodeKind::Text(_)))
        .collect();
    assert_eq!(spans.len(), numbers);
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    live.set_jobs(Pool::new(sprig_jobs::Scoped(4)));
    let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
    let (mut texts, mut moved) = (Vec::new(), Vec::new());
    // Each round: what every number becomes, whether the workers leave them to the engine, and whether the
    // lane takes them (once the cells have learned their envelopes, two rounds after a layout).
    type Number<'a> = &'a dyn Fn(usize) -> String;
    let rounds: [(Number<'_>, bool, bool); 8] = [
        (&|i| format!("{}.25", i * 3), false, false),
        (&|i| format!("{}.5", i * 7 % 1000), false, false),
        (&|i| format!("{}.75", i), false, true),
        (&|i| format!("{}.8", i * 11 % 1000), true, true),
        // One too wide for its column, among many that fit: none is taken.
        (
            &|i| {
                if i == 500 {
                    "a number far too wide for any column".into()
                } else {
                    format!("{i}.1")
                }
            },
            false,
            false,
        ),
        (&|i| format!("{i}.0"), false, false),
        (&|i| format!("{i}.2"), false, false),
        (&|i| format!("{i}.3"), false, true),
    ];
    let mut was_laned = false;
    for (k, (number, declined, laned)) in rounds.into_iter().enumerate() {
        for (i, &t) in spans.iter().enumerate() {
            let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
                panic!("text")
            };
            s.set(&number(i));
        }
        live.lane.declined = declined;
        let before = live.built.as_ref().map_or(0, |b| b.laned);
        let (retried, planned) = (live.lane.retried, live.lane.planned);
        texts.clear();
        let new = live.update(
            &tree,
            &atoms,
            &styles,
            &mut engine,
            vp,
            &spans,
            &mut last,
            &mut moved,
            &mut texts,
        );
        let what = format!("round {k}");
        let taken = live.built.as_ref().map_or(0, |b| b.laned).saturating_sub(before);
        assert_eq!(taken, if laned { numbers } else { 0 }, "{what}");
        // The workers lay every number out themselves, their shapers learning as the engine's does.
        let left = if laned && declined { numbers } else { 0 };
        assert_eq!(live.lane.retried - retried, left, "{what}");
        // Taken as the round before took them, where each goes is known.
        let again = if laned && was_laned { numbers } else { 0 };
        assert_eq!(live.lane.planned - planned, again, "{what}");
        was_laned = laned;
        if let Some(new) = new {
            live.recycle(std::mem::replace(&mut last, new));
        }
        moved.clear();
        let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
        assert_same_layout(&last, &fresh, &what);
        for (a, b) in last.texts.iter().zip(&fresh.texts) {
            assert_eq!(a.content.text, b.content.text, "{what}");
            assert_eq!(a.paragraph.glyphs, b.paragraph.glyphs, "{what}");
        }
    }
}

#[test]
fn plain_text_changes_skip_reading_the_run() {
    let html = r#"<div class="grid"><span id="n">1.00</span><span id="l">a label</span></div>
        <p id="m">mixed <b>bold</b> text</p><div id="p">pre</div><div class="wrap"><span id="w">short</span></div>"#;
    let css = ".grid { display: grid; grid-template-columns: repeat(2, 1fr); gap: 4px } #n { text-align: right }
        .wrap { width: 80px } b { font-size: 20px } #p { white-space: pre }";
    let vp = fixed(400.0, 300.0);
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
    // Each change, and whether it skips reading the run.
    let changes = [
        ("n", "2.50", true),
        ("n", "12345.67", true),
        ("l", "another label here", true),
        ("l", "x", true),
        ("p", "pre text", true),
        // What white-space rules change.
        ("l", " leading", false),
        ("l", "trailing ", false),
        ("l", "two  spaces", false),
        ("l", "a\ttab", false),
        ("p", "a\nnewline", false),
        ("l", "caf\u{e9}", false),
        // Read again, each is still one run: plain text after it skips reading it again.
        ("p", "back", true),
        ("l", "plain again", true),
        // A leaf of more than one node: text in an element in its run.
        ("m", "changed ", false),
        ("w", "a line too long for its box", false),
    ];
    for (id, text_now, retexted) in changes {
        let t = text(&tree, id);
        let NodeKind::Text(s) = &mut tree.get_mut(t).unwrap().kind else {
            panic!("text")
        };
        s.set(text_now);
        let before = live.built.as_ref().unwrap().retexted;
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
            live.built.as_ref().unwrap().retexted - before,
            retexted as usize,
            "{what}"
        );
        if let Some(new) = new {
            live.recycle(std::mem::replace(&mut last, new));
        }
        moved.clear();
        let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
        assert_same_layout(&last, &fresh, &what);
        for (a, b) in last.texts.iter().zip(&fresh.texts) {
            assert_eq!(a.content.text, b.content.text, "{what}");
            assert_eq!(a.content.runs, b.content.runs, "{what}");
            assert_eq!(a.content.run_styles, b.content.run_styles, "{what}");
        }
    }
}

/// Text the lane keeps changing holds its own content and paragraph, changed in place; anything else done
/// shares the content with its leaf again (from boxes and shared contents the lane keeps, so going back and
/// forth makes none), and the lane takes it as its own again after. Each step is as laid out afresh.
#[test]
fn laned_texts_hold_their_own_and_share_again() {
    let html = r#"<div class="grid"><span id="a">1.00</span><span id="b">2.00</span><span id="c">label</span></div>"#;
    let css = ".grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 4px }";
    let vp = fixed(400.0, 300.0);
    let (mut tree, atoms, styles) = styled(html, css, vp);
    let text = |tree: &Tree, id: &str| {
        let a = atoms.get(id).unwrap();
        let el = tree
            .descendants(tree.root())
            .find(|&n| tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap();
        tree.children(el).next().unwrap()
    };
    let (a, b, c) = (text(&tree, "a"), text(&tree, "b"), text(&tree, "c"));
    let mut engine = TextEngine::new();
    let mut live = Layouter::default();
    let mut last = live.layout(&tree, &atoms, &styles, &mut engine, vp, None);
    let (mut texts, mut moved) = (Vec::new(), Vec::new());
    let index = |last: &LayoutResult, now: &str| last.texts.iter().position(|t| t.content.text == now).unwrap();
    // Each step: the texts it changes, to what, and whether the lane takes them: `None` while it's measuring
    // them again, and may or may not.
    type Step<'a> = (&'a [(NodeId, &'a str)], Option<bool>);
    let steps: [Step<'_>; 12] = [
        (&[(a, "1.25"), (b, "2.25")], None),
        (&[(a, "1.50"), (b, "2.50")], None),
        (&[(a, "1.75"), (b, "2.75")], Some(true)),
        (&[(a, "1.80"), (b, "2.80")], Some(true)),
        // Not plain text: laid out the general way, the contents shared again first.
        (&[(c, "two  spaces")], Some(false)),
        (&[(a, "3.00"), (b, "4.00")], None),
        (&[(a, "3.10"), (b, "4.10")], None),
        (&[(a, "3.20"), (b, "4.20")], Some(true)),
        (&[(c, "back  again")], Some(false)),
        (&[(a, "5.00"), (b, "6.00")], None),
        (&[(a, "5.10"), (b, "6.10")], None),
        (&[(a, "5.20"), (b, "6.20")], Some(true)),
    ];
    for (k, (changes, laned)) in steps.into_iter().enumerate() {
        for &(n, now) in changes {
            let NodeKind::Text(s) = &mut tree.get_mut(n).unwrap().kind else {
                panic!("text")
            };
            s.set(now);
        }
        let ids: Vec<NodeId> = changes.iter().map(|c| c.0).collect();
        let before = live.built.as_ref().unwrap().laned;
        texts.clear();
        let new = live.update(
            &tree,
            &atoms,
            &styles,
            &mut engine,
            vp,
            &ids,
            &mut last,
            &mut moved,
            &mut texts,
        );
        if let Some(new) = new {
            live.recycle(std::mem::replace(&mut last, new));
        }
        moved.clear();
        let what = format!("step {k}");
        let took = live.built.as_ref().unwrap().laned - before;
        if let Some(laned) = laned {
            assert_eq!(took, if laned { changes.len() } else { 0 }, "{what}");
        }
        if took > 0 {
            for &(_, now) in changes {
                let t = &last.texts[index(&last, now)];
                assert!(matches!(t.content, Held::Own(_)), "{what}: own content");
                assert!(matches!(t.paragraph, Held::Own(_)), "{what}: own paragraph");
            }
        }
        if laned == Some(false) {
            // Every content its leaf's again.
            let built = live.built.as_ref().unwrap();
            for leaf in &built.leaves {
                if let Walked::Text { index, .. } = leaf.walked {
                    assert!(!leaf.stale, "{what}");
                    assert!(last.texts[index as usize].content.is(&leaf.content), "{what}: shared");
                }
            }
        }
        // Going back and forth keeps two of each at most, made the first time.
        assert!(live.lane.boxes.len() + live.lane.arcs.len() <= 2, "{what}");
        let fresh = layout(&tree, &atoms, &styles, &mut TextEngine::new(), vp);
        assert_same_layout(&last, &fresh, &what);
        for (x, y) in last.texts.iter().zip(&fresh.texts) {
            assert_eq!(x.content.text, y.content.text, "{what}");
            assert_eq!(x.content.runs, y.content.runs, "{what}");
            assert_eq!(x.paragraph.glyphs.len(), y.paragraph.glyphs.len(), "{what}");
        }
    }
}
