//! What a backend would have: the core's writes, replayed into plain memory, against the core's own records.

use super::*;
use sprig_document::{Damage, Document, User, Viewport};

/// A backend's buffers, in memory.
#[derive(Default)]
struct Replay {
    buffers: [Vec<u8>; 9],
}

impl Replay {
    /// Does what a backend does: grows what the core says to (a new buffer starts empty), then copies.
    fn apply(&mut self, core: &mut RenderCore, step: &str) {
        for b in Buffer::ALL {
            let capacity = core.capacity(b) as usize;
            let buffer = &mut self.buffers[b as usize];
            if buffer.len() < capacity {
                *buffer = vec![0; capacity];
            }
        }
        for w in core.writes() {
            let buffer = &mut self.buffers[w.buffer as usize];
            let at = w.offset as usize;
            assert!(
                at + w.data.len() <= buffer.len(),
                "{step}: a write past {:?}'s room",
                w.buffer
            );
            assert!(
                at.is_multiple_of(4) && w.data.len().is_multiple_of(4),
                "{step}: an unaligned write"
            );
            buffer[at..at + w.data.len()].copy_from_slice(w.data);
        }
        core.clear_writes();
        self.check(core, step);
    }

    /// Every buffer holds what the core says it does.
    fn check(&self, core: &RenderCore, step: &str) {
        let same = |b: Buffer, at: usize, want: &[u8]| {
            let have = &self.buffers[b as usize][at..at + want.len()];
            if have != want {
                let first = have.iter().zip(want).position(|(a, b)| a != b).unwrap();
                panic!("{step}: {b:?} differs from byte {} on", at + first);
            }
        };
        same(Buffer::Instances, 0, bytemuck::cast_slice(&core.cpu_hot));
        same(Buffer::Colors, 0, bytemuck::cast_slice(&core.cpu_colors));
        same(Buffer::Colds, 0, bytemuck::cast_slice(&core.cpu_colds));
        same(Buffer::Clips, 0, bytemuck::cast_slice(&core.cpu_clips));
        same(Buffer::Stops, 0, bytemuck::cast_slice(&core.cpu_stops));
        same(Buffer::Xforms, 0, bytemuck::cast_slice(&core.cpu_xforms));
        same(Buffer::Globals, 0, &core.cpu_globals);
        same(Buffer::Effects, 0, bytemuck::cast_slice(core.fx.instances()));
        same(Buffer::EffectGlobals, 0, &core.effect_globals);
        if let Some((first, rest)) = core.track_records.split_first() {
            // The first record holds the time it was last drawn at.
            let mut first = *first;
            first.head[2] = ((core.track_time - core.track_base) as f32).to_bits();
            let at = core.track_at as usize * size_of::<Cold>();
            same(Buffer::Colds, at, bytemuck::bytes_of(&first));
            same(Buffer::Colds, at + size_of::<TrackRecord>(), bytemuck::cast_slice(rest));
        }
    }
}

const PAGE: &str = r##"<html><head><style>
    body { margin: 0; font-size: 14px; background: white }
    .card { margin: 8px; padding: 12px; background: #eee; border-radius: 6px }
    .card:hover { background: #ddf }
    .dark { color: white; background: #223 }
    .grow { padding: 30px }
    .fade { transition: background-color 1s linear, opacity 1s linear; opacity: 0.8 }
    .fade:hover { opacity: 0.5 }
    #t { transform: rotate(3deg) }
    #t:hover { transform: rotate(6deg) translate(4px, 2px) }
    #c { width: 60px; height: 18px; overflow: hidden; border-radius: 9px }
    svg { color: #36c }
    svg:hover { color: #c63 }
</style></head><body>
    <svg id="i" width="24" height="24"><path id="ip" d="M4 4H20V20H4Z" fill="currentColor"/>
        <defs><linearGradient id="g"><stop offset="0" stop-color="currentColor"/><stop offset="1" stop-color="#fff"/>
        </linearGradient></defs><rect x="6" y="6" width="12" height="12" fill="url(#g)"/></svg>
    <div id="t"><span>Tilted</span></div>
    <div id="c"><span>Clipped text here</span></div>
    <div class="card fade" id="b"><p>Faded <b>card</b></p></div>
    <div class="card" id="a"><p id="p">Hover me</p></div>
</body></html>"##;

#[test]
fn replayed_writes_are_the_cores_records() {
    let viewport = Viewport {
        width: 320.0,
        height: 240.0,
        auto_height: true,
    };
    let scale = 1.5;
    let mut doc = Document::from_html("core.html", PAGE);
    assert_eq!(doc.update(viewport), Damage::Full);
    let mut list = doc.current().unwrap().display_list.scaled(scale);
    let mut core = RenderCore::new(8192);
    let mut replay = Replay::default();
    core.prepare(&list, doc.engine_mut());
    replay.apply(&mut core, "first");
    let a = doc.element_by_id("a").unwrap();
    let b = doc.element_by_id("b").unwrap();
    let tilt = doc.element_by_id("t").unwrap();
    let icon = doc.element_by_id("i").unwrap();
    let icon_path = doc.element_by_id("ip").unwrap();
    let text = doc.tree().children(doc.element_by_id("p").unwrap()).next().unwrap();
    type Step = (&'static str, Box<dyn Fn(&mut Document)>);
    let steps: Vec<Step> = vec![
        ("tilt", Box::new(move |d| d.set_hovered(User::FIRST, Some(tilt)))),
        ("svg", Box::new(move |d| d.set_hovered(User::FIRST, Some(icon)))),
        (
            "svg-path",
            Box::new(move |d| _ = d.set_attr(icon_path, "d", Some("M4 12L12 4L20 12L12 20Z"))),
        ),
        ("hover-a", Box::new(move |d| d.set_hovered(User::FIRST, Some(a)))),
        ("dark", Box::new(move |d| _ = d.set_class(a, "dark", true))),
        ("light", Box::new(move |d| _ = d.set_class(a, "dark", false))),
        ("longer", Box::new(move |d| _ = d.set_text(text, "Hover me, quickly!"))),
        ("shorter", Box::new(move |d| _ = d.set_text(text, "Hi"))),
        ("fade", Box::new(move |d| d.set_hovered(User::FIRST, Some(b)))),
        ("tick", Box::new(|d| d.set_time(0.25))),
        ("tick-again", Box::new(|d| d.set_time(0.5))),
        ("grow", Box::new(move |d| _ = d.set_class(a, "grow", true))),
        ("leave", Box::new(move |d| d.set_hovered(User::FIRST, None))),
        ("done", Box::new(|d| d.set_time(2.0))),
    ];
    let mut patched = 0;
    for (name, change) in steps {
        change(&mut doc);
        match doc.update(viewport) {
            Damage::None => core.set_time(doc.current().unwrap().display_list.time),
            Damage::Paint(ranges) => {
                list.patch_scaled(&doc.current().unwrap().display_list, &ranges, scale);
                patched += usize::from(core.patch(&list, &ranges, doc.engine_mut()));
            }
            Damage::Splice(edit) => {
                list.splice_scaled(&doc.current().unwrap().display_list, &edit, scale);
                core.splice(&list, &edit, doc.engine_mut());
            }
            Damage::Full => {
                list = doc.current().unwrap().display_list.scaled(scale);
                core.prepare(&list, doc.engine_mut());
            }
        }
        replay.apply(&mut core, name);
        // The view moves with a write of the root's uniforms alone.
        core.set_view((400, 300), (0.0, 10.0));
        replay.apply(&mut core, name);
    }
    assert!(patched >= 6, "{patched} patched");
}

/// The atlas as a backend's texture holds it: the core's atlas writes, replayed.
#[derive(Default)]
struct AtlasReplay {
    size: u32,
    texels: Vec<u8>,
}

impl AtlasReplay {
    /// Copies the atlas writes waiting, leaving them for the buffer replay to clear.
    fn apply(&mut self, core: &RenderCore) {
        if self.size != core.atlas_size() {
            self.size = core.atlas_size();
            self.texels = vec![0; (self.size * self.size) as usize];
        }
        for w in core.atlas_writes() {
            for row in 0..w.height {
                let at = ((w.y + row) * self.size + w.x) as usize;
                let from = (row * w.width) as usize;
                self.texels[at..at + w.width as usize].copy_from_slice(&w.pixels[from..from + w.width as usize]);
            }
        }
    }
}

#[test]
fn a_core_that_forgot_its_glyphs_draws_another_document_as_a_fresh_core_does() {
    // Two pages through one core, each with a text engine of its own: once the core forgot the first page's
    // glyphs, it draws the second as a core that never saw the first does.
    let first =
        r#"<html><body style="margin:0"><p style="font-weight:800">Heavy words</p><p>Plain words</p></body></html>"#;
    let second =
        r#"<html><body style="margin:0"><p>Plain words</p><p style="font-weight:800">Heavy words</p></body></html>"#;
    let viewport = Viewport {
        width: 240.0,
        height: 120.0,
        auto_height: true,
    };
    let frame = |html: &str| {
        let mut doc = Document::from_html("forget.html", html);
        doc.update(viewport);
        doc
    };
    let mut used = RenderCore::new(4096);
    let (mut replay, mut atlas) = (Replay::default(), AtlasReplay::default());
    let mut a = frame(first);
    let list = a.current().unwrap().display_list.clone();
    used.prepare(&list, a.engine_mut());
    atlas.apply(&used);
    used.forget_glyphs();
    assert!(!used.is_prepared(), "nothing to draw until the next prepare");
    // What the second page writes, over a texture of its own: the first page's texels it leaves alone are in no
    // slot it draws from.
    atlas = AtlasReplay::default();
    let mut b = frame(second);
    let list = b.current().unwrap().display_list.clone();
    used.prepare(&list, b.engine_mut());
    atlas.apply(&used);
    replay.apply(&mut used, "forgot");

    let mut fresh = RenderCore::new(4096);
    let mut fresh_atlas = AtlasReplay::default();
    let mut b = frame(second);
    fresh.prepare(&list, b.engine_mut());
    fresh_atlas.apply(&fresh);
    let hot = |core: &RenderCore| bytemuck::cast_slice::<Hot, u8>(&core.cpu_hot).to_vec();
    assert!(hot(&used) == hot(&fresh), "the instances aren't a fresh core's");
    assert_eq!(atlas.size, fresh_atlas.size);
    assert!(atlas.texels == fresh_atlas.texels, "the atlas isn't a fresh core's");
}

#[test]
fn layers_at_one_depth_share_a_texture_without_overlapping() {
    let pass = |bounds: [i32; 4], items: Vec<PassItem>| Pass {
        bounds,
        items,
        composited: true,
        target: 0,
        offset: [0; 2],
    };
    // The root composites two layers and a masked pair; the first layer composites another, which has a canvas.
    let mut passes = vec![
        pass(
            [0, 0, 800, 600],
            vec![
                PassItem::Layer(1, 0),
                PassItem::Layer(2, 1),
                PassItem::Masked(4, Some(5), 2),
            ],
        ),
        pass([10, 10, 210, 110], vec![PassItem::Layer(3, 3)]),
        pass([300, 10, 360, 300], vec![PassItem::Instances(0..1)]),
        pass([20, 20, 120, 60], vec![PassItem::Host(0)]),
        pass([400, 10, 500, 90], vec![PassItem::Instances(0..1)]),
        pass([400, 10, 500, 90], vec![PassItem::Instances(0..1)]),
    ];
    let (mut depths, mut order, mut targets) = (Vec::new(), Vec::new(), Vec::new());
    place_passes(&mut passes, 512, &mut depths, &mut order, &mut targets);
    assert_eq!(passes[0].target, 0, "the root draws into the frame");
    let (shallow, deep) = (passes[1].target, passes[3].target);
    assert!(
        [2, 4, 5].iter().all(|&i| passes[i].target == shallow),
        "one depth, one texture"
    );
    assert!(deep > shallow, "deeper ones come later");
    assert_eq!(targets[deep - 1], passes[3].size(), "a canvas's pass has its own");
    let rect = |p: &Pass| {
        let (w, h) = p.size();
        [p.offset[0], p.offset[1], p.offset[0] + w, p.offset[1] + h]
    };
    let shared: Vec<_> = [1, 2, 4, 5].iter().map(|&i| rect(&passes[i])).collect();
    for (i, a) in shared.iter().enumerate() {
        let size = targets[shallow - 1];
        assert!(
            a[2] <= size.0 && a[3] <= size.1,
            "inside the texture: {a:?} in {size:?}"
        );
        for b in &shared[i + 1..] {
            assert!(
                a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1],
                "{a:?} overlaps {b:?}"
            );
        }
    }
}

#[test]
fn glyph_runs_moved_past_a_slide_draw_what_looking_them_up_draws() {
    // A list sliding across chunks takes rows out of the display list and puts others in: a full build (as a
    // splice falls back to) moves the runs that stayed from where they were before, wherever that is now, and
    // draws what it would looking each glyph up.
    let mut html = String::from(
        r#"<html><head><style>body { margin: 0; font-size: 14px } .list { height: 200px; overflow-y: scroll }
        .row { display: flex; justify-content: space-between; padding: 2px 8px; border-bottom: 1px solid #ccc }
        </style></head><body><div class="list" id="l">"#,
    );
    for i in 0..400 {
        html.push_str(&format!(
            r#"<div class="row"><span>Row</span><span>{}</span></div>"#,
            i * 37
        ));
    }
    html.push_str("</div></body></html>");
    let viewport = Viewport {
        width: 240.0,
        height: 200.0,
        auto_height: false,
    };
    let mut doc = Document::from_html("slide.html", &html);
    doc.update(viewport);
    let list = doc.element_by_id("l").unwrap();
    let mut core = RenderCore::new(4096);
    let dl = doc.current().unwrap().display_list.clone();
    core.prepare(&dl, doc.engine_mut());
    let hot = |core: &RenderCore| bytemuck::cast_slice::<Hot, u8>(&core.cpu_hot).to_vec();
    let mut full = 0;
    for y in [37.0, 150.0, 300.0, 333.0, 700.0, 640.0, 200.0, 0.0, 2000.0, 1900.0] {
        doc.scroll_to(list, (0.0, y));
        match doc.update(viewport) {
            Damage::Full => {}
            Damage::Splice(edit) => doc.give_back_splice(edit),
            _ => continue,
        }
        full += 1;
        let dl = doc.current().unwrap().display_list.clone();
        core.prepare(&dl, doc.engine_mut());
        let moved = hot(&core);
        // The same list again, with nothing before it to move from.
        core.records.clear();
        core.cpu_hot.clear();
        core.prepare(&dl, doc.engine_mut());
        assert!(
            moved == hot(&core),
            "at {y}: the moved runs aren't what looking them up draws"
        );
    }
    assert!(full >= 5, "{full} full builds");
}

#[test]
fn layers_past_the_budget_fade_what_they_draw_and_patch_as_a_fresh_build_draws() {
    let page = r##"<html><head><style>
        body { margin: 0; background: white }
        div { width: 100px; height: 40px; background: #36c; opacity: 0.6; isolation: isolate }
        div:hover { opacity: 0.3 }
    </style></head><body>
        <div id="a"></div><div></div><div></div><div></div><div id="e"></div>
    </body></html>"##;
    let viewport = Viewport {
        width: 200.0,
        height: 300.0,
        auto_height: false,
    };
    let mut doc = Document::from_html("budget.html", page);
    doc.update(viewport);
    let mut list = doc.current().unwrap().display_list.clone();
    let built = |list: &DisplayList, doc: &mut Document| {
        let mut core = RenderCore::new(8192);
        // Room for two and a half of them: the third goes past it.
        core.set_layer_budget(10_000);
        core.prepare(list, doc.engine_mut());
        core
    };
    let mut core = built(&list, &mut doc);
    let mut replay = Replay::default();
    replay.apply(&mut core, "first");
    let layers = core.passes().iter().skip(1).filter(|p| p.composited).count();
    let fades = core.cpu_clips.iter().filter(|c| c.flags & FADES != 0).count();
    assert_eq!((layers, fades), (3, 2), "three layers, then fades");
    for (name, id) in [("faded", "e"), ("layer", "a")] {
        let node = doc.element_by_id(id).unwrap();
        doc.set_hovered(User::FIRST, Some(node));
        let Damage::Paint(ranges) = doc.update(viewport) else {
            panic!("{name}: hovering repaints");
        };
        list.patch_scaled(&doc.current().unwrap().display_list, &ranges, 1.0);
        assert!(core.patch(&list, &ranges, doc.engine_mut()), "{name}: patched");
        replay.apply(&mut core, name);
        let fresh = built(&list, &mut doc);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&core.cpu_clips),
            bytemuck::cast_slice::<_, u8>(&fresh.cpu_clips),
            "{name}: the fades are a fresh build's"
        );
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&core.cpu_colds),
            bytemuck::cast_slice::<_, u8>(&fresh.cpu_colds),
            "{name}: the composites are a fresh build's"
        );
    }
}

/// What a core draws, in order, pass by pass: each instance drawn with its color, and the rest of it (its cold
/// record) in place of where that is, as words; each composite and canvas as what it composites or where.
fn drawn(core: &RenderCore) -> Vec<Vec<u32>> {
    // A transform as the shader takes it: a relative one is its parent's, moved.
    let xform = |k: u32| {
        let x = core.cpu_xforms[k as usize];
        let (x, by) = match x.it[3] == 1.0 {
            true => (core.cpu_xforms[x.it[2].to_bits() as usize], [x.t[0], x.t[1]]),
            false => (x, [0.0; 2]),
        };
        let words: &[u32] = bytemuck::cast_slice(std::slice::from_ref(&x));
        [words, &by.map(f32::to_bits)].concat()
    };
    let instance = |i: u32| {
        let h = core.cpu_hot[i as usize];
        let mut words = vec![h.kind, core.cpu_colors[i as usize]];
        words.extend_from_slice(bytemuck::cast_slice(&[core.cpu_clips[h.clip as usize]]));
        words.extend(xform(h.transform));
        words.extend(h.rect.map(f32::to_bits));
        if h.kind & KIND == BARE_GLYPH || h.more == 0 {
            words.push(h.more);
        } else {
            // A gradient's stops as they are, not where.
            let mut cold = core.cpu_colds[h.more as usize];
            let stops = match h.kind & KIND {
                LINEAR | RADIAL | CONIC => Some(std::mem::take(&mut cold.stops) as usize),
                _ => None,
            };
            words.extend_from_slice(bytemuck::cast_slice(&[cold]));
            if let Some(stops) = stops {
                let records = &core.cpu_stops[stops..stops + cold.flags as usize];
                words.extend(records.iter().flat_map(|s| [s.offset.to_bits(), s.color]));
            }
        }
        words
    };
    let mut out = Vec::new();
    for (p, pass) in core.passes.iter().enumerate() {
        out.push(vec![u32::MAX, p as u32, pass.composited as u32]);
        out.push(pass.bounds.map(|v| v as u32).to_vec());
        for item in &pass.items {
            match *item {
                PassItem::Instances(ref r) => {
                    out.extend(
                        r.clone()
                            .filter(|&i| hot_words(&core.cpu_hot[i as usize]).iter().any(|&w| w != 0))
                            .map(instance),
                    );
                }
                PassItem::Layer(c, i) => out.push([vec![u32::MAX - 1, c as u32], instance(i)].concat()),
                PassItem::Masked(c, m, i) => {
                    let m = m.map_or(u32::MAX, |m| m as u32);
                    out.push([vec![u32::MAX - 2, c as u32, m], instance(i)].concat());
                }
                PassItem::Host(h) => out.push(vec![u32::MAX - 3, core.hosts[h].cmd as u32]),
                PassItem::Effect(h) => out.push(vec![u32::MAX - 4, core.hosts[h].cmd as u32]),
            }
        }
    }
    out
}

/// A list of rows in a scroller, `rows` of them, each a border, two runs of text, and with `extra` inside.
fn rows_page(rows: usize, extra: &str) -> String {
    let mut html = String::from(
        r#"<html><head><style>body { margin: 0; font-size: 14px } .list { height: 200px; overflow-y: scroll }
        .row { display: flex; justify-content: space-between; padding: 2px 8px; border-bottom: 1px solid #ccc }
        .g { background: linear-gradient(#fff, #ccd) } .r { border-radius: 4px; background: #eef }
        </style></head><body><p>Above</p><div class="list" id="l">"#,
    );
    for i in 0..rows {
        let class = ["", " g", " r"][i % 3];
        html.push_str(&format!(
            r#"<div class="row{class}"><span>Row</span>{extra}<span>{}</span></div>"#,
            i * 37
        ));
    }
    html.push_str("</div><p>Below</p></body></html>");
    html
}

/// Scrolls the list of `html` to each of `ys`, splicing what each slide changed into a core, and checks it draws
/// what a core that built the list afresh draws, and that its writes bring a backend's buffers in step. Returns
/// how many it spliced and how many it built whole instead.
fn splice_through(html: &str, ys: impl IntoIterator<Item = f32>) -> (usize, usize) {
    let viewport = Viewport {
        width: 240.0,
        height: 300.0,
        auto_height: false,
    };
    let mut doc = Document::from_html("splice.html", html);
    doc.update(viewport);
    let list = doc.element_by_id("l").unwrap();
    let mut core = RenderCore::new(4096);
    let mut replay = Replay::default();
    let dl = doc.current().unwrap().display_list.clone();
    core.prepare(&dl, doc.engine_mut());
    replay.apply(&mut core, "first");
    let (mut spliced, mut built) = (0, 0);
    for y in ys {
        doc.scroll_to(list, (0.0, y));
        let damage = doc.update(viewport);
        let dl = doc.current().unwrap().display_list.clone();
        match &damage {
            Damage::Splice(edit) => {
                if core.splice(&dl, edit, doc.engine_mut()) {
                    spliced += 1;
                } else {
                    built += 1;
                }
            }
            Damage::Paint(ranges) => _ = core.patch(&dl, ranges, doc.engine_mut()),
            Damage::Full => core.prepare(&dl, doc.engine_mut()),
            Damage::None => {}
        }
        replay.apply(&mut core, &format!("at {y}"));
        // A fresh core with the same atlas, so each glyph is where the spliced core has it.
        let mut fresh = RenderCore::new(4096);
        std::mem::swap(&mut fresh.atlas, &mut core.atlas);
        fresh.prepare(&dl, doc.engine_mut());
        std::mem::swap(&mut fresh.atlas, &mut core.atlas);
        let (have, want) = (drawn(&core), drawn(&fresh));
        if have != want {
            let at = have
                .iter()
                .zip(&want)
                .position(|(a, b)| a != b)
                .unwrap_or(have.len().min(want.len()));
            panic!(
                "at {y}: the spliced core draws otherwise than a fresh one from {at} of {} / {}: {:?} / {:?}
items {:?}
fresh {:?}",
                have.len(),
                want.len(),
                have.get(at),
                want.get(at),
                core.passes[0].items,
                fresh.passes[0].items
            );
        }
        let clips = |c: &RenderCore| bytemuck::cast_slice::<_, u8>(&c.cpu_clips).to_vec();
        assert!(clips(&core) == clips(&fresh), "at {y}: other clips");
        assert_eq!(core.records.len(), dl.cmds.len(), "at {y}");
        doc.give_back_damage(damage);
    }
    (spliced, built)
}

#[test]
fn a_spliced_core_draws_what_a_fresh_one_does() {
    // Down by a chunk and a bit at a time, back up, and jumps: rows slide in at one end and out at the other, or
    // the window moves past them all.
    let ys = (0..40)
        .map(|k| k as f32 * 37.0)
        .chain((0..30).map(|k| 1400.0 - k as f32 * 53.0))
        .chain([3000.0, 2950.0, 0.0, 10.0, 5000.0]);
    let (spliced, built) = splice_through(&rows_page(400, ""), ys);
    assert!(spliced >= 20, "{spliced} spliced, {built} built");
}

#[test]
fn splices_past_their_room_build_whole_and_carry_on() {
    // Down a long list a row's height and a half at a time: what splices leave behind piles up until a build
    // compacts it, and splicing goes on after.
    let ys = (0..600).map(|k| k as f32 * 31.0);
    let (spliced, built) = splice_through(&rows_page(1200, ""), ys);
    assert!(spliced >= 100 && built >= 1, "{spliced} spliced, {built} built");
}

#[test]
fn rows_with_a_canvas_or_clip_build_whole() {
    // A row that clips or holds a canvas doesn't only draw: the list it slides into is built afresh.
    let ys = (0..12).map(|k| k as f32 * 61.0);
    let (spliced, _) = splice_through(&rows_page(300, r#"<canvas width="8" height="8"></canvas>"#), ys);
    assert_eq!(spliced, 0);
}

/// An effect's shapes are made again each frame, wherever its box is now: a core that patched, moved and
/// ticked makes those a fresh core makes for the same list, and its writes keep a backend's buffers in step.
#[test]
fn effects_patched_and_ticked_are_what_a_fresh_core_makes() {
    let html = r#"<html><head><style>body { margin: 0 }
        .zap { width: 50px; height: 20px; margin: 16px; effect: lightning; --lightning-reach: 6px }
        .zap.hot { --lightning-color: #fc6 }
        #t { transition: transform 1s linear }
        #t.on { transform: translate(30px, 10px) }
        #f { opacity: 0.4 }
        #b { transition: --lightning-reach 0.5s linear, --lightning-color 0.5s ease-out }
        #b.wide { --lightning-reach: 14px; --lightning-color: #6cf }</style></head>
        <body><div class="zap" id="z"></div><div class="zap" id="t"></div>
        <div id="f"><div class="zap"></div></div><div class="zap" id="b"></div></body></html>"#;
    let viewport = Viewport {
        width: 200.0,
        height: 200.0,
        auto_height: false,
    };
    let scale = 2.0;
    let mut doc = Document::from_html("effects.html", html);
    doc.register_effect("lightning", sprig_fx::lightning::Lightning::default());
    assert_eq!(doc.update(viewport), Damage::Full);
    let mut list = doc.current().unwrap().display_list.scaled(scale);
    let mut core = RenderCore::new(8192);
    let mut replay = Replay::default();
    core.prepare(&list, doc.engine_mut());
    replay.apply(&mut core, "first");
    assert!(!core.fx.is_empty(), "the effects drew");
    let (z, t) = (doc.element_by_id("z").unwrap(), doc.element_by_id("t").unwrap());
    let b = doc.element_by_id("b").unwrap();
    type Step = (&'static str, Box<dyn Fn(&mut Document)>);
    let steps: Vec<Step> = vec![
        ("tick", Box::new(|d| d.set_time(0.1))),
        ("hot", Box::new(move |d| _ = d.set_class(z, "hot", true))),
        ("move", Box::new(move |d| _ = d.set_class(t, "on", true))),
        ("moving", Box::new(|d| d.set_time(0.4))),
        ("moved", Box::new(|d| d.set_time(1.5))),
        ("cold", Box::new(move |d| _ = d.set_class(z, "hot", false))),
        ("later", Box::new(|d| d.set_time(2.0))),
        ("widen", Box::new(move |d| _ = d.set_class(b, "wide", true))),
        ("widening", Box::new(|d| d.set_time(2.2))),
        ("narrow", Box::new(move |d| _ = d.set_class(b, "wide", false))),
        ("narrowing", Box::new(|d| d.set_time(2.25))),
        ("narrowed", Box::new(|d| d.set_time(3.0))),
    ];
    let mut ticks = 0;
    // Inputs set live, or transitioning, patch in place: what changes is the call, not the boxes.
    let in_place = ["hot", "cold", "widen", "narrow", "narrowed"];
    for (name, change) in steps {
        change(&mut doc);
        match doc.update(viewport) {
            Damage::None => {
                core.set_time(doc.current().unwrap().display_list.time);
                ticks += 1;
            }
            Damage::Paint(ranges) => {
                list.patch_scaled(&doc.current().unwrap().display_list, &ranges, scale);
                let patched = core.patch(&list, &ranges, doc.engine_mut());
                assert!(patched || !in_place.contains(&name), "{name} was built again");
            }
            Damage::Splice(edit) => {
                list.splice_scaled(&doc.current().unwrap().display_list, &edit, scale);
                core.splice(&list, &edit, doc.engine_mut());
            }
            Damage::Full => {
                assert!(!in_place.contains(&name), "{name} drew the page anew");
                list = doc.current().unwrap().display_list.scaled(scale);
                core.prepare(&list, doc.engine_mut());
            }
        }
        replay.apply(&mut core, name);
        let mut fresh = RenderCore::new(8192);
        let mut now = doc.current().unwrap().display_list.scaled(scale);
        now.time = doc.current().unwrap().display_list.time;
        fresh.prepare(&now, doc.engine_mut());
        let bytes = |c: &RenderCore| bytemuck::cast_slice::<_, u8>(c.fx.instances()).to_vec();
        assert!(bytes(&core) == bytes(&fresh), "{name}: other shapes");
        let slots = |c: &RenderCore| {
            c.hosts
                .iter()
                .map(|h| (h.bounds, h.effect.as_ref().map(|e| e.instances.clone())))
                .collect::<Vec<_>>()
        };
        assert_eq!(slots(&core), slots(&fresh), "{name}");
    }
    assert!(ticks >= 2, "{ticks} frames from the clock alone");
}
