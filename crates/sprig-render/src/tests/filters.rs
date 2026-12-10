//! `filter` as passes: a blur's two, a drop shadow's, the matrix its last composite carries, and patching inside;
//! and `backdrop-filter`'s pass, which draws again what was drawn under it.

use super::*;

const VIEW: Viewport = Viewport {
    width: 200.0,
    height: 200.0,
    auto_height: false,
};

fn page(filter: &str) -> String {
    format!(
        r##"<html><head><style>
        body {{ margin: 0; background: white }}
        #f {{ margin: 40px; width: 60px; height: 60px; filter: {filter} }}
        i {{ display: block; height: 20px; background: #36c }}
        i:hover {{ background: #c63 }}
    </style></head><body><div id="f"><i id="a"></i><i></i></div></body></html>"##
    )
}

fn core_for(doc: &mut Document, list: &DisplayList) -> RenderCore {
    let mut core = RenderCore::new(8192);
    core.prepare(list, doc.engine_mut());
    core
}

/// Every composite, as (the pass it's in, the pass it reads, its instance's kind and cold record).
fn composites(core: &RenderCore) -> Vec<(usize, usize, u32, Cold)> {
    let mut out = Vec::new();
    for (p, pass) in core.passes.iter().enumerate() {
        for item in &pass.items {
            if let PassItem::Layer(c, i) = *item {
                let h = core.cpu_hot[i as usize];
                out.push((p, c, h.kind & KIND, core.cpu_colds[h.more as usize]));
            }
        }
    }
    out
}

/// A pass never reads the texture it draws into, and what it reads is drawn first.
fn check_order(core: &RenderCore) {
    for (p, c, ..) in composites(core) {
        let (reader, read) = (&core.passes[p], &core.passes[c]);
        assert_ne!(reader.target, read.target, "pass {p} reads {c}, in its own texture");
    }
}

#[test]
fn a_blur_is_two_passes_the_size_of_what_it_blurs() {
    let mut doc = Document::from_html("blur.html", &page("blur(4px)"));
    doc.update(VIEW);
    let list = doc.current().unwrap().display_list.clone();
    let core = core_for(&mut doc, &list);
    let c = composites(&core);
    // The page composites the y pass, which blurs the x pass, which blurs what's drawn.
    let kinds: Vec<_> = c.iter().map(|&(p, r, k, cold)| (p, r, k, cold.flags)).collect();
    assert_eq!(
        kinds,
        [(0, 3, LAYER, 0), (2, 1, BLUR, 0), (3, 2, BLUR, BLUR_DOWN)],
        "{c:?}"
    );
    // What's drawn (the two stripes), then grown by the blur's reach (12 pixels) along x, then along y.
    let bounds = |p: usize| core.passes[p].bounds;
    assert_eq!(
        [bounds(1), bounds(2), bounds(3)],
        [[40, 40, 100, 80], [28, 40, 112, 80], [28, 28, 112, 92]]
    );
    assert_eq!(c[1].3.aux0, [40.0, 40.0, 60.0, 40.0], "what the x pass reads");
    assert_eq!(c[1].3.param, 4.0, "sigma");
    check_order(&core);
}

#[test]
fn color_filters_ride_on_the_last_composite() {
    let mut doc = Document::from_html("matrix.html", &page("grayscale(1) opacity(0.5)"));
    doc.update(VIEW);
    let list = doc.current().unwrap().display_list.clone();
    let core = core_for(&mut doc, &list);
    let c = composites(&core);
    assert_eq!(c.len(), 1, "{c:?}");
    let (_, _, kind, cold) = c[0];
    assert_eq!((kind, cold.flags), (LAYER, LAYER_MATRIX));
    let m = core.cpu_colds[cold.stops as usize];
    // Grayscale's first row, halved with the alpha.
    assert!((m.radii[0] - 0.2126 * 0.5).abs() < 1e-4, "{:?}", m.radii);
    assert_eq!(f32::from_bits(m.flags), 0.5, "alpha by alpha");
}

#[test]
fn a_drop_shadow_reads_its_content_twice() {
    let mut doc = Document::from_html("shadow.html", &page("drop-shadow(4px 6px 2px #000) invert(1)"));
    doc.update(VIEW);
    let list = doc.current().unwrap().display_list.clone();
    let core = core_for(&mut doc, &list);
    let c = composites(&core);
    let content = c.iter().find(|x| x.2 == BLUR).unwrap().1;
    // Blurred x then y, then the shadow and the content composited over it, then the result into the page.
    assert_eq!(c.iter().filter(|x| x.1 == content).count(), 2, "{c:?}");
    let last = c[0];
    assert_eq!((last.0, last.2, last.3.flags), (0, LAYER, LAYER_MATRIX));
    check_order(&core);
}

/// Restyling what's inside a filter patches what a fresh core builds.
#[test]
fn patched_inside_a_filter_is_what_a_fresh_core_draws() {
    for filter in [
        "blur(3px)",
        "drop-shadow(2px 2px 4px #0008)",
        "sepia(1)",
        "blur(2px) hue-rotate(90deg)",
    ] {
        let mut doc = Document::from_html("patch.html", &page(filter));
        doc.update(VIEW);
        let mut list = doc.current().unwrap().display_list.clone();
        let mut core = core_for(&mut doc, &list);
        let node = doc.element_by_id("a").unwrap();
        doc.set_hovered(User::FIRST, Some(node));
        let Damage::Paint(ranges) = doc.update(VIEW) else {
            panic!("{filter}: hovering repaints");
        };
        list.patch_scaled(&doc.current().unwrap().display_list, &ranges, 1.0);
        if !core.patch(&list, &ranges, doc.engine_mut()) {
            core.prepare(&list, doc.engine_mut());
        }
        let fresh = core_for(&mut doc, &list);
        assert_eq!(drawn(&core), drawn(&fresh), "{filter}");
        check_order(&core);
    }
}

fn glass(filter: &str) -> String {
    format!(
        r##"<html><head><style>
        body {{ margin: 0; background: white }}
        i {{ display: block; height: 20px; background: #36c }}
        i:hover {{ background: #c63 }}
        #g {{ position: absolute; left: 40px; top: 10px; width: 60px; height: 30px; border-radius: 8px; backdrop-filter: {filter} }}
    </style></head><body><i id="a"></i><i></i><div id="g"></div></body></html>"##
    )
}

#[test]
fn a_backdrop_copies_what_its_pass_holds_and_filters_that() {
    let mut doc = Document::from_html("glass.html", &glass("blur(2px)"));
    doc.update(VIEW);
    let list = doc.current().unwrap().display_list.clone();
    let core = core_for(&mut doc, &list);
    let c = composites(&core);
    let kinds: Vec<_> = c.iter().map(|&(p, r, k, cold)| (p, r, k, cold.flags)).collect();
    assert_eq!(
        kinds,
        [(0, 3, LAYER, 0), (2, 1, BLUR, 0), (3, 2, BLUR, BLUR_DOWN)],
        "{c:?}"
    );
    // The pass under it is a copy of what the root holds then, over the box as far as the blur reaches (6
    // pixels): it draws nothing itself. It and the blur's passes draw when the root gets to the backdrop, which
    // comes before the blur's composite.
    let copy = &core.passes[1];
    assert_eq!(copy.bounds, [34, 4, 106, 46]);
    assert!(copy.items.is_empty());
    assert!(core.passes[1..4].iter().all(|p| p.late));
    let at = core.passes[0]
        .items
        .iter()
        .position(|item| matches!(item, PassItem::Backdrop(0)));
    let layer = core.passes[0]
        .items
        .iter()
        .position(|item| matches!(item, PassItem::Layer(3, _)));
    assert!(at.is_some() && at < layer, "{:?}", core.passes[0].items);
    let b = core.backdrop_copy(0, 0).expect("a copy");
    assert_eq!((b.src, b.pass, b.passes), ([34, 4, 72, 42], 1, 2..4));
    check_order(&core);
}

/// Restyling what's under a backdrop patches what a fresh core builds: its pass draws the same instances.
#[test]
fn patched_under_a_backdrop_is_what_a_fresh_core_draws() {
    for filter in ["blur(3px)", "invert(1)", "drop-shadow(2px 2px 4px #0008) grayscale(1)"] {
        let mut doc = Document::from_html("patch.html", &glass(filter));
        doc.update(VIEW);
        let mut list = doc.current().unwrap().display_list.clone();
        let mut core = core_for(&mut doc, &list);
        let node = doc.element_by_id("a").unwrap();
        doc.set_hovered(User::FIRST, Some(node));
        let Damage::Paint(ranges) = doc.update(VIEW) else {
            panic!("{filter}: hovering repaints");
        };
        list.patch_scaled(&doc.current().unwrap().display_list, &ranges, 1.0);
        if !core.patch(&list, &ranges, doc.engine_mut()) {
            core.prepare(&list, doc.engine_mut());
        }
        let fresh = core_for(&mut doc, &list);
        assert_eq!(drawn(&core), drawn(&fresh), "{filter}");
        assert_eq!(core.passes.len(), fresh.passes.len(), "{filter}");
        check_order(&core);
    }
}
