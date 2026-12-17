//! Work the renderer skips draws what the CPU reference draws: clips that can't cut what's in them, patched as
//! what's in them moves out of them, what opaque boxes hide, as they turn translucent or move away, and layers
//! kept from frame to frame until what they draw changes, and backdrops until what's under them does.
//!
//! Without a GPU the tests say so and pass.

use sprig_document::{Damage, Document, NodeId, Viewport};

use crate::common::*;

/// Clips nested three deep on whole pixels, with boxes inside that overflow them, and a panel with a clip of its
/// own that moves.
const NESTED: &str = r##"<html><head><style>
    body { margin: 0; background: white }
    #app { position: absolute; inset: 0; overflow: hidden }
    #game { position: absolute; left: 10px; top: 10px; width: 300px; height: 200px; overflow: hidden }
    #scene { position: absolute; inset: 0; overflow: hidden; background: #234 }
    #wide { position: absolute; left: -40px; top: 20px; width: 400px; height: 30px;
        background: linear-gradient(90deg, #c33, #fc3) }
    #panel { position: absolute; left: 50px; top: 70px; width: 120px; height: 90px; overflow: hidden;
        background: #eee; font-size: 14px }
    #inner { position: absolute; left: -20px; top: 10px; width: 200px; height: 40px; background: #36c;
        border-radius: 6px }
</style></head><body><div id="app"><div id="game"><div id="scene">
    <div id="wide"></div><div id="panel"><div id="inner"></div>Cut off at the edge</div>
</div></div></div></body></html>"##;

/// The panel and what's in it moved by whole pixels and fractions, out past its clip and the clips around it,
/// and back: each move a patch, drawn as the CPU draws it, at whole and fractional scales.
#[test]
fn clips_skipped_then_moved_out_of_draw_what_the_cpu_draws() {
    let Some(mut gpu) = gpu() else { return };
    let viewport = Viewport {
        width: 320.0,
        height: 220.0,
        auto_height: false,
    };
    for scale in [1.0, 2.0, 1.25] {
        let mut doc = Document::from_html("plain-clips.html", NESTED);
        let panel = doc.element_by_id("panel").unwrap();
        let inner = doc.element_by_id("inner").unwrap();
        doc.set_translate(panel, Some((0.0, 0.0)));
        doc.set_translate(inner, Some((0.0, 0.0)));
        assert_eq!(doc.update(viewport), Damage::Full);
        let mut list = doc.current().unwrap().display_list.scaled(scale);
        gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
        let moves = [
            ((0.0, 0.0), (0.0, 0.0)),
            ((5.0, 3.0), (60.0, 0.0)),
            ((5.5, 3.25), (60.0, 0.0)),
            ((-80.0, 20.0), (-90.0, 30.0)),
            ((220.0, 150.0), (0.5, 0.0)),
            ((0.0, 0.0), (0.0, 0.0)),
        ];
        for (k, (p, i)) in moves.into_iter().enumerate() {
            if k > 0 {
                doc.set_translate(panel, Some(p));
                doc.set_translate(inner, Some(i));
                let Damage::Paint(ranges) = doc.update(viewport) else {
                    panic!("move {k}: expected a paint-only update")
                };
                list.patch_scaled(&doc.current().unwrap().display_list, &ranges, scale);
                assert!(
                    gpu.renderer
                        .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut()),
                    "move {k}: patched"
                );
                doc.give_back(ranges);
            }
            let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
            let image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
            let frame = doc.current().unwrap().clone();
            let cpu = doc.render(&frame, scale);
            check(&format!("plain-clips-{k}"), &cpu, &image, scale);
        }
    }
}

/// A sky over the page with boxes under and over it, and a panel with a box under it.
const SKY: &str = r##"<html><head><style>
    body { margin: 0; background: #888 }
    #app { position: absolute; inset: 0; overflow: hidden }
    #under { position: absolute; left: 20px; top: 20px; width: 60px; height: 40px; background: #c33 }
    #sky { position: absolute; inset: 0; background: linear-gradient(#124, #48c) }
    #sky.thin { background: linear-gradient(#124, #48c8) }
    #sky.low { top: 30px }
    #low { position: absolute; left: 210px; top: 110px; width: 50px; height: 30px; background: #3c3 }
    #panel { position: absolute; left: 200px; top: 100px; width: 150px; height: 150px; background: #eee }
    #panel.away { left: 240px }
    #panel.see { background: #eee8 }
    #over { position: absolute; left: 40px; top: 200px; width: 80px; height: 30px; background: #36c }
</style></head><body><div id="app">
    <div id="under"></div><div id="sky"></div><div id="low"></div><div id="panel"></div><div id="over"></div>
</div></body></html>"##;

/// What the sky and the panel hide is left out, and shows again, as the CPU draws it, when they turn translucent
/// or move off it, each a patch.
#[test]
fn what_opaque_boxes_hide_shows_again_when_they_change() {
    let Some(mut gpu) = gpu() else { return };
    let viewport = Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: false,
    };
    for scale in [1.0, 1.5] {
        let mut doc = Document::from_html("occluders.html", SKY);
        let sky = doc.element_by_id("sky").unwrap();
        let panel = doc.element_by_id("panel").unwrap();
        assert_eq!(doc.update(viewport), Damage::Full);
        let mut list = doc.current().unwrap().display_list.scaled(scale);
        gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
        let steps: [(&str, NodeId, &str, bool); 7] = [
            ("first", sky, "", false),
            ("thin", sky, "thin", true),
            ("thick", sky, "thin", false),
            ("low", sky, "low", true),
            ("away", panel, "away", true),
            ("see", panel, "see", true),
            ("back", panel, "away", false),
        ];
        for (name, node, class, on) in steps {
            if !class.is_empty() {
                doc.set_class(node, class, on);
                let Damage::Paint(ranges) = doc.update(viewport) else {
                    panic!("{name}: expected a paint-only update")
                };
                list.patch_scaled(&doc.current().unwrap().display_list, &ranges, scale);
                assert!(
                    gpu.renderer
                        .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut()),
                    "{name}: patched"
                );
                doc.give_back(ranges);
            }
            let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
            let image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
            let frame = doc.current().unwrap().clone();
            let cpu = doc.render(&frame, scale);
            check(&format!("occluders-{name}"), &cpu, &image, scale);
        }
    }
}

/// A projected floor, an isolated panel, a blurred box and a mask, with a box that moves outside all of them.
const LAYERS: &str = r##"<html><head><style>
    body { margin: 0; background: #222 }
    #floor { position: absolute; left: 20px; top: 150px; width: 300px; height: 120px;
        transform: perspective(300px) rotateX(40deg); background: linear-gradient(#345, #789) }
    #floor.far { left: 40px }
    #tile { position: absolute; left: 10px; top: 10px; width: 60px; height: 40px; background: #c93 }
    #tile.green { background: #3c6 }
    #glass { position: absolute; left: 20px; top: 20px; width: 120px; height: 80px; isolation: isolate;
        opacity: 0.8; background: #c33 }
    #glass.blue { background: #33c }
    #dot { position: absolute; left: 10px; top: 10px; width: 20px; height: 20px; background: #eee }
    #blurred { position: absolute; left: 200px; top: 20px; width: 80px; height: 60px; filter: blur(3px);
        background: #3c3 }
    #blurred.red { background: #c33 }
    #masked { position: absolute; left: 300px; top: 100px; width: 60px; height: 40px; background: #39c;
        mask-image: linear-gradient(black, transparent) }
    #spin { position: absolute; left: 340px; top: 20px; width: 30px; height: 30px; background: #fc3 }
</style></head><body>
    <div id="floor"><div id="tile"></div></div>
    <div id="glass"><div id="dot"></div></div>
    <div id="blurred"></div><div id="masked"></div><div id="spin"></div>
</body></html>"##;

/// Layers drawn once and kept while the page around them changes, then changed themselves, each a patch drawn
/// twice: what's kept and what's drawn again is what the CPU draws.
#[test]
fn layers_kept_then_changed_draw_what_the_cpu_draws() {
    let Some(mut gpu) = gpu() else { return };
    let viewport = Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: false,
    };
    for scale in [1.0, 2.0] {
        let mut doc = Document::from_html("layers-kept.html", LAYERS);
        let glass = doc.element_by_id("glass").unwrap();
        let dot = doc.element_by_id("dot").unwrap();
        let floor = doc.element_by_id("floor").unwrap();
        let tile = doc.element_by_id("tile").unwrap();
        let blurred = doc.element_by_id("blurred").unwrap();
        let spin = doc.element_by_id("spin").unwrap();
        doc.set_translate(spin, Some((0.0, 0.0)));
        doc.set_translate(dot, Some((0.0, 0.0)));
        assert_eq!(doc.update(viewport), Damage::Full);
        let mut list = doc.current().unwrap().display_list.scaled(scale);
        gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
        type Step = (&'static str, Box<dyn Fn(&mut Document)>);
        let steps: Vec<Step> = vec![
            ("first", Box::new(|_| {})),
            (
                "spin",
                Box::new(move |d| _ = d.set_translate(spin, Some((-30.0, 40.0)))),
            ),
            ("blue", Box::new(move |d| _ = d.set_class(glass, "blue", true))),
            ("dot", Box::new(move |d| _ = d.set_translate(dot, Some((50.0, 30.0))))),
            ("red", Box::new(move |d| _ = d.set_class(blurred, "red", true))),
            ("green", Box::new(move |d| _ = d.set_class(tile, "green", true))),
            ("far", Box::new(move |d| _ = d.set_class(floor, "far", true))),
            (
                "spin back",
                Box::new(move |d| _ = d.set_translate(spin, Some((0.0, 0.0)))),
            ),
        ];
        for (name, change) in steps {
            if name != "first" {
                change(&mut doc);
                let Damage::Paint(ranges) = doc.update(viewport) else {
                    panic!("{name}: expected a paint-only update")
                };
                list.patch_scaled(&doc.current().unwrap().display_list, &ranges, scale);
                // Moving the projected floor may build whole.
                let patched = gpu
                    .renderer
                    .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut());
                assert!(patched || name == "far", "{name}: patched");
                doc.give_back(ranges);
            }
            let frame = doc.current().unwrap().clone();
            let cpu = doc.render(&frame, scale);
            // Drawn after the change, then again with nothing changed: the second keeps every layer.
            for again in ["", " again"] {
                let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
                let image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
                check(&format!("layers-kept-{name}{again}"), &cpu, &image, scale);
            }
        }
    }
}

/// Frosted glass over a box, with one over it, and glass in an isolated panel.
const GLASS: &str = r##"<html><head><style>
    body { margin: 0; background: #234 }
    #under { position: absolute; left: 20px; top: 20px; width: 80px; height: 60px; background: #c93 }
    #under.green { background: #3c6 }
    #glass { position: absolute; left: 40px; top: 30px; width: 100px; height: 60px;
        backdrop-filter: blur(4px) saturate(2); background: rgba(255, 255, 255, 0.2) }
    #over { position: absolute; left: 120px; top: 60px; width: 40px; height: 40px; background: #eee }
    #over.red { background: #e33 }
    #panel { position: absolute; left: 20px; top: 150px; width: 200px; height: 100px; isolation: isolate;
        opacity: 0.9; background: #456 }
    #panel.dark { background: #123 }
    #dot { position: absolute; left: 30px; top: 20px; width: 30px; height: 30px; background: #fc3 }
    #pane { position: absolute; left: 10px; top: 10px; width: 80px; height: 50px; backdrop-filter: blur(2px) }
</style></head><body>
    <div id="under"></div><div id="glass"></div><div id="over"></div>
    <div id="panel"><div id="dot"></div><div id="pane"></div></div>
</body></html>"##;

/// Backdrops drawn once and kept while what's over them changes, then drawn again as what's under them does,
/// each step drawn twice: what's kept is what the CPU draws, and what the core keeps the renderer skips.
#[test]
fn backdrops_kept_then_changed_draw_what_the_cpu_draws() {
    let Some(mut gpu) = gpu() else { return };
    let viewport = Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: false,
    };
    for scale in [1.0, 1.5] {
        let mut doc = Document::from_html("backdrops-kept.html", GLASS);
        let [under, over, panel, dot] = ["under", "over", "panel", "dot"].map(|id| doc.element_by_id(id).unwrap());
        doc.set_translate(dot, Some((0.0, 0.0)));
        assert_eq!(doc.update(viewport), Damage::Full);
        let mut list = doc.current().unwrap().display_list.scaled(scale);
        gpu.renderer.set_backdrop(Some(wgpu::Color::TRANSPARENT));
        gpu.renderer.prepare(&gpu.device, &gpu.queue, &list, doc.engine_mut());
        type Step = (&'static str, Box<dyn Fn(&mut Document)>, [bool; 2]);
        // Each with what the core keeps when it's drawn again.
        let steps: Vec<Step> = vec![
            ("first", Box::new(|_| {}), [true, true]),
            (
                "over",
                Box::new(move |d| _ = d.set_class(over, "red", true)),
                [true, true],
            ),
            (
                "under",
                Box::new(move |d| _ = d.set_class(under, "green", true)),
                [true, true],
            ),
            (
                "dot",
                Box::new(move |d| _ = d.set_translate(dot, Some((30.0, 10.0)))),
                [true, true],
            ),
            (
                "dark",
                Box::new(move |d| _ = d.set_class(panel, "dark", true)),
                [true, true],
            ),
        ];
        for (name, change, kept) in steps {
            if name != "first" {
                change(&mut doc);
                let Damage::Paint(ranges) = doc.update(viewport) else {
                    panic!("{name}: expected a paint-only update")
                };
                list.patch_scaled(&doc.current().unwrap().display_list, &ranges, scale);
                let patched = gpu
                    .renderer
                    .patch(&gpu.device, &gpu.queue, &list, &ranges, doc.engine_mut());
                assert!(patched, "{name}: patched");
                doc.give_back(ranges);
            }
            let frame = doc.current().unwrap().clone();
            let cpu = doc.render(&frame, scale);
            for again in ["", " again"] {
                let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
                let image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
                check(&format!("backdrops-kept-{name}{again}"), &cpu, &image, scale);
                if again.is_empty() {
                    continue;
                }
                assert_eq!(gpu.renderer.core().backdrops_kept(), kept, "{name}{again} at {scale}x");
            }
        }
        // Drawn over what the target held, under an opaque canvas color that hides it: still kept.
        gpu.renderer.set_backdrop(None);
        let size = (list.size.0.ceil() as u32, list.size.1.ceil() as u32);
        let frame = doc.current().unwrap().clone();
        let cpu = doc.render(&frame, scale);
        for again in ["", " again"] {
            let image = gpu.renderer.capture(&gpu.device, &gpu.queue, size);
            check(&format!("backdrops-loaded{again}"), &cpu, &image, scale);
        }
        assert_eq!(gpu.renderer.core().backdrops_kept(), [true, true]);
    }
}
