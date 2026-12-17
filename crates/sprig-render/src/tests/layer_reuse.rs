//! Layers kept from frame to frame: a pass [`RenderCore::passes_changed`] calls unchanged draws what it drew at
//! the last look, and layers away from what changed, moved or animates are kept.

use super::*;

const VIEW: Viewport = Viewport {
    width: 400.0,
    height: 300.0,
    auto_height: false,
};

/// A projected floor (with a blurred patch of fog, so it's drawn into a layer that lands projected rather than
/// drawn straight through its projection), an isolated panel, a blurred box and a mask, with a box that moves outside all of them.
const LAYERS: &str = r##"<html><head><style>
    body { margin: 0; background: #222 }
    #floor { position: absolute; left: 20px; top: 150px; width: 300px; height: 120px;
        transform: perspective(300px) rotateX(40deg); background: linear-gradient(#345, #789) }
    #floor.far { left: 40px }
    #tile { position: absolute; left: 10px; top: 10px; width: 60px; height: 40px; background: #c93 }
    #tile.green { background: #3c6 }
    #fog { position: absolute; left: 200px; top: 60px; width: 60px; height: 30px; background: #ddd;
        filter: blur(2px) }
    #glass { position: absolute; left: 20px; top: 20px; width: 120px; height: 80px; isolation: isolate;
        opacity: 0.8; background: #c33; font-size: 14px }
    #glass.blue { background: #33c }
    #dot { position: absolute; left: 10px; top: 10px; width: 20px; height: 20px; background: #eee }
    #dot.pulse { background: #e33; transition: background-color 1s }
    #blurred { position: absolute; left: 200px; top: 20px; width: 80px; height: 60px; filter: blur(3px);
        background: #3c3 }
    #masked { position: absolute; left: 300px; top: 100px; width: 60px; height: 40px; background: #39c;
        mask-image: linear-gradient(black, transparent) }
    #spin { position: absolute; left: 340px; top: 20px; width: 30px; height: 30px; background: #fc3;
        transition: transform 1s }
    #spin.turned { transform: rotate(90deg) }
</style></head><body>
    <div id="floor"><div id="tile"></div><div id="fog"></div></div>
    <div id="glass"><div id="dot"></div>Glass</div>
    <div id="blurred"></div><div id="masked"></div><div id="spin"></div>
</body></html>"##;

/// [`occlusion::drawn_culled`] of each pass, with its place in its target and its uniforms: everything a pass's
/// draws read, but for the atlas.
fn by_pass(core: &mut RenderCore) -> Vec<Vec<Vec<u32>>> {
    let mut out: Vec<Vec<Vec<u32>>> = Vec::new();
    for words in occlusion::drawn_culled(core) {
        if words.len() == 4 && words[0] == u32::MAX {
            out.push(Vec::new());
        }
        out.last_mut().expect("a pass first").push(words);
    }
    for (i, pass) in out.iter_mut().enumerate() {
        let p = &core.passes[i];
        pass.push(vec![p.target as u32, p.offset[0], p.offset[1]]);
        let at = i * GLOBALS_STRIDE as usize;
        let globals = &core.cpu_globals[at..at + size_of::<Globals>()];
        pass.push(globals.iter().map(|&b| u32::from(b)).collect());
    }
    out
}

/// Looks at which passes changed, checking that each one called unchanged draws what it drew at the last look
/// (`last`, which this updates), and returns which changed.
pub(super) fn look(core: &mut RenderCore, last: &mut Vec<Vec<Vec<u32>>>, step: &str) -> Vec<bool> {
    let changed = core.passes_changed().to_vec();
    assert_eq!(changed.len(), core.passes.len(), "{step}");
    assert!(changed[0], "{step}: the root pass is drawn every time");
    let now = by_pass(core);
    for (i, pass) in now.iter().enumerate() {
        assert!(
            changed[i] || last.get(i) == Some(pass),
            "{step}: pass {i} was kept but draws otherwise"
        );
    }
    *last = now;
    changed
}

/// The layer passes, which a backend may keep.
fn layers(core: &RenderCore) -> Vec<usize> {
    (1..core.passes.len())
        .filter(|&i| core.passes[i].composited && !core.passes[i].late)
        .collect()
}

fn changed_layers(core: &RenderCore, changed: &[bool]) -> usize {
    layers(core).into_iter().filter(|&i| changed[i]).count()
}

/// [`look`], counting the layers that changed.
fn layers_changed(core: &mut RenderCore, last: &mut Vec<Vec<Vec<u32>>>, step: &str) -> usize {
    let changed = look(core, last, step);
    changed_layers(core, &changed)
}

/// Patches the change made to `doc` into `core`, returning whether it patched rather than building whole.
fn patch(doc: &mut Document, list: &mut DisplayList, core: &mut RenderCore, step: &str) -> bool {
    let damage = doc.update(VIEW);
    let patched = match &damage {
        Damage::Paint(ranges) => {
            list.patch_scaled(&doc.current().unwrap().display_list, ranges, 1.0);
            core.patch(list, ranges, doc.engine_mut())
        }
        other => panic!("{step}: a paint-only change: {other:?}"),
    };
    doc.give_back_damage(damage);
    core.clear_writes();
    patched
}

fn patched(doc: &mut Document, list: &mut DisplayList, core: &mut RenderCore, step: &str) {
    assert!(patch(doc, list, core, step), "{step}: patched");
}

#[test]
fn layers_are_kept_until_what_they_draw_changes() {
    let mut doc = Document::from_html("layers.html", LAYERS);
    let glass = doc.element_by_id("glass").unwrap();
    let dot = doc.element_by_id("dot").unwrap();
    let floor = doc.element_by_id("floor").unwrap();
    let tile = doc.element_by_id("tile").unwrap();
    let spin = doc.element_by_id("spin").unwrap();
    doc.set_translate(spin, Some((0.0, 0.0)));
    doc.update(VIEW);
    let mut list = doc.current().unwrap().display_list.clone();
    let mut core = RenderCore::new(8192);
    core.prepare(&list, doc.engine_mut());
    core.clear_writes();
    let mut last = Vec::new();
    let all = layers(&core).len();
    assert!(
        all >= 4,
        "a layer each for the floor, the glass, the blur and the mask: {all}"
    );
    let changed = look(&mut core, &mut last, "first");
    assert!(changed.iter().all(|&c| c), "everything is new after a build");
    let changed = look(&mut core, &mut last, "again");
    assert_eq!(changed_layers(&core, &changed), 0, "nothing changed since");

    // A color in the glass: its layer, and nothing else.
    doc.set_class(glass, "blue", true);
    patched(&mut doc, &mut list, &mut core, "blue");
    let changed = look(&mut core, &mut last, "blue");
    assert_eq!(changed_layers(&core, &changed), 1, "blue: {changed:?}");
    assert_eq!(layers_changed(&mut core, &mut last, "blue again"), 0);

    // A color on the projected floor: its layer.
    doc.set_class(tile, "green", true);
    patched(&mut doc, &mut list, &mut core, "green");
    assert_eq!(layers_changed(&mut core, &mut last, "green"), 1);

    // A box outside every layer, moved by a patch and then turned by a running transition, frame by frame.
    doc.set_translate(spin, Some((-20.0, 30.0)));
    patched(&mut doc, &mut list, &mut core, "moved");
    assert_eq!(layers_changed(&mut core, &mut last, "moved"), 0);
    doc.set_class(spin, "turned", true);
    // A transform a transition starts to move may build whole.
    patch(&mut doc, &mut list, &mut core, "turning");
    look(&mut core, &mut last, "turning");
    for frame in 1..=6 {
        let step = format!("turning frame {frame}");
        core.set_time(list.time + f64::from(frame) / 10.0);
        assert!(!core.writes.is_empty(), "{step}: the transform is written");
        core.clear_writes();
        assert_eq!(layers_changed(&mut core, &mut last, &step), 0, "{step}");
    }

    // A transition in the glass: its layer changes at every look, written or not.
    doc.set_class(dot, "pulse", true);
    patched(&mut doc, &mut list, &mut core, "pulse");
    for k in 0..3 {
        let changed = look(&mut core, &mut last, "pulse");
        assert_eq!(changed_layers(&core, &changed), 1, "pulse look {k}");
    }

    // The floor moved (which may build whole): its layer, and the glass's still.
    doc.set_class(floor, "far", true);
    patch(&mut doc, &mut list, &mut core, "far");
    let changed = look(&mut core, &mut last, "far");
    assert!(changed_layers(&core, &changed) >= 2, "far: {changed:?}");

    // A scroll moves the view, not the layers.
    core.set_view((300, 200), (10.0, 20.0));
    core.clear_writes();
    look(&mut core, &mut last, "scrolled");

    // A new build changes everything again.
    core.prepare(&list, doc.engine_mut());
    core.clear_writes();
    assert!(look(&mut core, &mut last, "built").iter().all(|&c| c));
}

/// Rows of isolated badges scrolled through a list, each step spliced, patched or built as the document has it:
/// what's kept is what was drawn.
#[test]
fn spliced_layers_are_kept_only_as_they_were() {
    let html = rows_page(
        200,
        r#"<b style="isolation: isolate; opacity: 0.6; background: #c33">!</b>"#,
    );
    let doc = Document::from_html("layer-rows.html", &html);
    let list = doc.element_by_id("l").unwrap();
    let mut steps = 0;
    splice_steps(doc, (0..20).map(|k| k as f32 * 37.0), |doc, &y| {
        _ = doc.scroll_to(list, (0.0, y));
        steps += 1;
    });
    assert_eq!(steps, 20);
}

/// Frosted glass over a box, with one over it, and glass in an isolated panel, on a see-through page: a backdrop
/// is kept while what's under it and the target it's over stay the same.
const GLASS: &str = r##"<html><head><style>
    body { margin: 0 }
    #ground { position: absolute; inset: 0; background: #234 }
    #under { position: absolute; left: 20px; top: 20px; width: 80px; height: 60px; background: #c93 }
    #under.green { background: #3c6 }
    #glass { position: absolute; left: 40px; top: 30px; width: 100px; height: 60px;
        backdrop-filter: blur(4px); background: rgba(255, 255, 255, 0.2) }
    #over { position: absolute; left: 200px; top: 20px; width: 40px; height: 40px; background: #eee }
    #over.red { background: #e33 }
    #panel { position: absolute; left: 20px; top: 150px; width: 200px; height: 100px; isolation: isolate;
        opacity: 0.9; background: #456 }
    #pane { position: absolute; left: 10px; top: 10px; width: 80px; height: 50px; backdrop-filter: blur(2px) }
    #pulse { position: absolute; left: 250px; top: 150px; width: 30px; height: 30px; background: #fc3 }
    #pulse.on { background: #3cf; transition: background-color 1s }
</style></head><body>
    <div id="ground"></div><div id="under"></div><div id="pulse"></div><div id="glass"></div><div id="over"></div>
    <div id="panel"><div id="pane"></div></div>
</body></html>"##;

/// [`look`], returning which backdrops are kept, and checking a kept one's passes are called unchanged.
fn backdrops_kept(core: &mut RenderCore, last: &mut Vec<Vec<Vec<u32>>>, step: &str) -> Vec<bool> {
    let changed = look(core, last, step);
    let kept = core.backdrops_kept().to_vec();
    assert_eq!(kept.len(), core.backdrops.len(), "{step}");
    for (b, &k) in kept.iter().enumerate() {
        let BackdropPasses { copy, end } = core.backdrops[b];
        assert_eq!(k, (copy..end).all(|c| !changed[c]), "{step}: backdrop {b}'s passes");
    }
    kept
}

#[test]
fn backdrops_are_kept_until_what_is_under_them_changes() {
    let mut doc = Document::from_html("glass.html", GLASS);
    let under = doc.element_by_id("under").unwrap();
    let over = doc.element_by_id("over").unwrap();
    let pulse = doc.element_by_id("pulse").unwrap();
    doc.update(VIEW);
    let mut list = doc.current().unwrap().display_list.clone();
    let mut core = RenderCore::new(8192);
    core.prepare(&list, doc.engine_mut());
    core.clear_writes();
    let mut last = Vec::new();
    assert_eq!(core.backdrops.len(), 2, "the glass and the pane");
    // The root pass's glass is over what the target held before the page, until it's cleared.
    let root = 0;
    assert_eq!(backdrops_kept(&mut core, &mut last, "first"), [false, false]);
    assert_eq!(backdrops_kept(&mut core, &mut last, "again"), [false, true]);
    core.set_root_clear(Some([1.0; 4]));
    assert_eq!(backdrops_kept(&mut core, &mut last, "cleared"), [false, true]);
    assert_eq!(backdrops_kept(&mut core, &mut last, "cleared again"), [true, true]);

    // Over the glass: kept.
    doc.set_class(over, "red", true);
    patched(&mut doc, &mut list, &mut core, "over");
    assert_eq!(backdrops_kept(&mut core, &mut last, "over"), [true, true]);

    // Under it: drawn again, then kept.
    doc.set_class(under, "green", true);
    patched(&mut doc, &mut list, &mut core, "under");
    assert!(!backdrops_kept(&mut core, &mut last, "under")[root]);
    assert!(backdrops_kept(&mut core, &mut last, "under again")[root]);

    // Cleared to another color, or not at all: drawn again.
    core.set_root_clear(Some([0.0; 4]));
    assert_eq!(backdrops_kept(&mut core, &mut last, "recolored"), [false, true]);
    core.set_root_clear(None);
    assert_eq!(backdrops_kept(&mut core, &mut last, "loaded"), [false, true]);
    core.set_root_clear(Some([0.0; 4]));
    backdrops_kept(&mut core, &mut last, "cleared once more");

    // A transition under it: drawn every time, the pane's still kept.
    doc.set_class(pulse, "on", true);
    patched(&mut doc, &mut list, &mut core, "pulse");
    for k in 0..3 {
        core.set_time(list.time + f64::from(k) / 10.0);
        core.clear_writes();
        assert_eq!(backdrops_kept(&mut core, &mut last, "pulse"), [false, true], "look {k}");
    }

    // A scroll: the root pass's drawn again; the pane, in a layer, kept.
    core.set_view((300, 200), (10.0, 20.0));
    core.clear_writes();
    assert_eq!(backdrops_kept(&mut core, &mut last, "scrolled"), [false, true]);

    // A build: everything's drawn again.
    core.prepare(&list, doc.engine_mut());
    core.clear_writes();
    assert_eq!(backdrops_kept(&mut core, &mut last, "built"), [false, false]);

    // On an opaque canvas color, what the target held doesn't show: kept, cleared or not.
    let opaque = GLASS.replace("body { margin: 0 }", "body { margin: 0; background: #123 }");
    let mut doc = Document::from_html("opaque-glass.html", &opaque);
    doc.update(VIEW);
    let list = doc.current().unwrap().display_list.clone();
    let mut core = RenderCore::new(8192);
    core.prepare(&list, doc.engine_mut());
    core.clear_writes();
    let mut last = Vec::new();
    assert_eq!(backdrops_kept(&mut core, &mut last, "opaque"), [false, false]);
    assert_eq!(backdrops_kept(&mut core, &mut last, "opaque again"), [true, true]);
}
