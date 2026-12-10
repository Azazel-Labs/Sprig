//! `filter`, drawn on the CPU: its blur, color matrices and drop shadows, and redrawing a filter's insides.

use super::*;

fn near(v: u8, want: u8, by: u8) -> bool {
    v.abs_diff(want) <= by
}

#[test]
fn blur_spreads_past_the_box() {
    let css = format!("{BASE} div {{ margin: 20px; width: 20px; height: 20px; background: #000; filter: blur(3px) }}");
    let (list, img) = draw("<div></div>", &css, 60.0, 60.0);
    assert!(list.cmds.iter().any(|c| matches!(c, Cmd::PushFilter(_))));
    // The middle stays black; the edge is half; it reaches out past the box, and no farther than 3 sigma.
    assert!(img.pixel(30, 30)[0] < 4, "{:?}", img.pixel(30, 30));
    let edge = img.pixel(20, 30)[0];
    assert!(near(edge, 128, 24), "edge {edge}");
    let out = img.pixel(17, 30)[0];
    assert!(out > edge && out < 250, "out {out}");
    assert_eq!(img.pixel(10, 30), [255, 255, 255, 255]);
}

#[test]
fn color_filters_are_one_matrix() {
    let red = |f: &str| {
        let css = format!("{BASE} div {{ width: 10px; height: 10px; background: #ff0000; filter: {f} }}");
        draw("<div></div>", &css, 10.0, 10.0).1.pixel(5, 5)
    };
    let gray = red("grayscale(1)");
    assert!(
        gray[0] == gray[1] && gray[1] == gray[2] && near(gray[0], 54, 2),
        "{gray:?}"
    );
    assert_eq!(red("invert(1)"), [0, 255, 255, 255]);
    let half = red("opacity(0.5)");
    assert!(near(half[0], 255, 1) && near(half[1], 128, 2), "{half:?}");
    let dark = red("brightness(0.5)");
    assert!(near(dark[0], 128, 2) && dark[1] == 0, "{dark:?}");
    // Run one after another, as one matrix.
    assert_eq!(red("invert(1) invert(1)"), [255, 0, 0, 255]);
    assert_eq!(red("hue-rotate(0deg) saturate(1) contrast(1)"), [255, 0, 0, 255]);
    assert_eq!(red("none"), [255, 0, 0, 255]);
}

#[test]
fn drop_shadows_follow_the_shape_under_it() {
    let css = format!(
        "{BASE} div {{ margin: 10px; width: 10px; height: 10px; background: #ff0000; filter: drop-shadow(5px 5px 0 #0000ff) }}"
    );
    let (_, img) = draw("<div></div>", &css, 40.0, 40.0);
    assert_eq!(img.pixel(12, 12), [255, 0, 0, 255]);
    assert_eq!(img.pixel(17, 17), [255, 0, 0, 255]);
    assert_eq!(img.pixel(22, 22), [0, 0, 255, 255]);
    assert_eq!(img.pixel(12, 22), [255, 255, 255, 255]);
    // The filter after a shadow runs over both.
    let css = format!(
        "{BASE} div {{ margin: 10px; width: 10px; height: 10px; background: #ff0000; filter: drop-shadow(5px 5px 0 #0000ff) invert(1) }}"
    );
    let (_, img) = draw("<div></div>", &css, 40.0, 40.0);
    assert_eq!(img.pixel(12, 12), [0, 255, 255, 255]);
    assert_eq!(img.pixel(22, 22), [255, 255, 0, 255]);
}

/// A filter's insides aren't clipped by what clips the element, until they're composited: a blur inside an
/// `overflow: hidden` box spreads up to its edge.
#[test]
fn outer_clips_cut_the_result_not_its_insides() {
    let css = format!(
        "{BASE} #c {{ width: 30px; height: 30px; overflow: hidden }} #f {{ margin-left: 20px; width: 20px; height: 30px; background: #000; filter: blur(2px) }}"
    );
    let (_, img) = draw("<div id=\"c\"><div id=\"f\"></div></div>", &css, 40.0, 30.0);
    // Black past the clip is blurred in from beyond it, so just inside the clip's edge is near black.
    assert!(img.pixel(29, 15)[0] < 8, "{:?}", img.pixel(29, 15));
    assert_eq!(img.pixel(35, 15), [255, 255, 255, 255]);
}

/// Changing what's under a filter redraws as far as the filter carries it: the same as drawing the list anew.
#[test]
fn redrawing_inside_a_filter_matches_a_fresh_drawing() {
    for filter in [
        "blur(4px)",
        "drop-shadow(6px 2px 3px #00f)",
        "grayscale(1) blur(1px)",
        "sepia(0.5)",
    ] {
        let css = format!(
            "{BASE} #f {{ margin: 15px; width: 30px; height: 30px; filter: {filter} }} i {{ display: block; height: 10px; background: #f00 }} #b {{ background: #0a0 }}"
        );
        let (list, _) = draw(
            "<div id=\"f\"><i id=\"a\"></i><i id=\"b\"></i><i></i></div>",
            &css,
            64.0,
            64.0,
        );
        let mut engine = TextEngine::new();
        let mut live = cpu::Renderer::new();
        live.render(&list, &mut engine, None);
        // Recolor the middle stripe, in place.
        let mut changed = list.clone();
        let at = changed
            .cmds
            .iter()
            .position(|c| matches!(c, Cmd::Fill { paint: Paint::Solid(c), .. } if c.to_hex() == "#00aa00"))
            .expect("the green stripe");
        if let Cmd::Fill { paint, .. } = &mut changed.cmds[at] {
            *paint = Paint::Solid(Color::rgba(0.0, 0.0, 1.0, 1.0));
        }
        let redrawn = live
            .render(&changed, &mut engine, Some(std::slice::from_ref(&(at..at + 1))))
            .clone();
        let fresh = cpu::render(&changed, &mut engine);
        assert!(redrawn.pixels == fresh.pixels, "{filter}: redrawn differs from fresh");
        assert!(redrawn.pixels != cpu::render(&list, &mut engine).pixels, "{filter}");
    }
}

/// Half black, half white, under a box at 10..50 by 10..50 that filters what's under it.
fn backdrop(filter: &str, extra: &str) -> (DisplayList, cpu::Image) {
    let css = format!(
        "{BASE} html {{ background: #fff }} #l {{ width: 30px; height: 60px; background: #000 }} #g {{ position: absolute; left: 10px; top: 10px; width: 40px; height: 40px; backdrop-filter: {filter} }} {extra}"
    );
    draw("<div id=\"l\"></div><div id=\"g\"></div>", &css, 60.0, 60.0)
}

#[test]
fn a_backdrop_filter_blurs_what_is_under_the_box_only() {
    let (list, img) = backdrop("blur(3px)", "");
    assert!(list.cmds.iter().any(|c| matches!(c, Cmd::Backdrop { .. })));
    // The edge between black and white is gray inside the box, and sharp outside it.
    let inside = img.pixel(30, 30)[0];
    assert!(near(inside, 128, 24), "inside {inside}");
    assert!(img.pixel(28, 30)[0] < inside && img.pixel(32, 30)[0] > inside);
    assert_eq!(img.pixel(29, 5), [0, 0, 0, 255]);
    assert_eq!(img.pixel(30, 5), [255, 255, 255, 255]);
    // Far from the edge, it's what it was.
    assert_eq!(img.pixel(15, 30), [0, 0, 0, 255]);
    assert_eq!(img.pixel(45, 30), [255, 255, 255, 255]);
}

#[test]
fn a_backdrop_filter_is_cut_to_the_rounded_box_and_under_its_background() {
    let (_, img) = backdrop(
        "invert(1)",
        "#g { border-radius: 20px; background: rgba(255, 0, 0, 0.5) } #l { background: #00f }",
    );
    // Inverted blue is yellow, under half red: orange; white inverted is black, under half red.
    let p = img.pixel(20, 30);
    assert!(near(p[0], 255, 2) && near(p[1], 128, 2) && p[2] < 2, "{p:?}");
    let p = img.pixel(40, 30);
    assert!(near(p[0], 128, 2) && p[1] < 2 && p[2] < 2, "{p:?}");
    // Past the rounded corner, nothing changed.
    assert_eq!(img.pixel(11, 11), [0, 0, 255, 255]);
}

#[test]
fn what_draws_after_a_backdrop_is_not_in_it() {
    let (_, img) = backdrop(
        "invert(1)",
        "#t { position: absolute; left: 35px; top: 35px; width: 10px; height: 10px; background: #f00 }",
    );
    assert_eq!(img.pixel(40, 20), [0, 0, 0, 255]);
    let css = format!(
        "{BASE} html {{ background: #fff }} #g {{ position: absolute; left: 10px; top: 10px; width: 40px; height: 40px; backdrop-filter: invert(1) }} #t {{ position: absolute; left: 35px; top: 35px; width: 10px; height: 10px; background: #f00 }}"
    );
    let (_, img) = draw("<div id=\"g\"></div><div id=\"t\"></div>", &css, 60.0, 60.0);
    assert_eq!(img.pixel(40, 40), [255, 0, 0, 255]);
    assert_eq!(img.pixel(20, 20), [0, 0, 0, 255]);
}

/// Changing what's under a backdrop redraws it as far as it carries the change: the same as drawing anew.
#[test]
fn redrawing_under_a_backdrop_matches_a_fresh_drawing() {
    for filter in ["blur(4px)", "invert(1) blur(1px)", "drop-shadow(3px 3px 2px #00f)"] {
        let css = format!(
            "{BASE} html {{ background: #fff }} i {{ display: block; height: 10px; background: #f00 }} #b {{ background: #0a0 }} #g {{ position: absolute; left: 6px; top: 4px; width: 30px; height: 20px; backdrop-filter: {filter} }}"
        );
        let (list, _) = draw(
            "<i id=\"a\"></i><i id=\"b\"></i><i></i><div id=\"g\"></div>",
            &css,
            64.0,
            64.0,
        );
        let mut engine = TextEngine::new();
        let mut live = cpu::Renderer::new();
        live.render(&list, &mut engine, None);
        let mut changed = list.clone();
        let at = changed
            .cmds
            .iter()
            .position(|c| matches!(c, Cmd::Fill { paint: Paint::Solid(c), .. } if c.to_hex() == "#00aa00"))
            .expect("the green stripe");
        if let Cmd::Fill { paint, .. } = &mut changed.cmds[at] {
            *paint = Paint::Solid(Color::rgba(0.0, 0.0, 1.0, 1.0));
        }
        let redrawn = live
            .render(&changed, &mut engine, Some(std::slice::from_ref(&(at..at + 1))))
            .clone();
        let fresh = cpu::render(&changed, &mut engine);
        assert!(redrawn.pixels == fresh.pixels, "{filter}: redrawn differs from fresh");
    }
}
