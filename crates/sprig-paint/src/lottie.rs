//! Lottie (Bodymovin) animations: a file is parsed once into a model, then drawn at any frame as [`Cmd::Path`]s,
//! so an animation is vector drawing like an svg's, with the same masks, gradients and caches.
//!
//! Drawn: shape layers (groups, paths, rectangles, ellipses, stars and polygons; fills, strokes with dashes,
//! linear and radial gradient fills and strokes; trim paths), solid layers, null layers, precompositions with time
//! remapping, parenting, layer masks (every mode, inverted, with opacity), track mattes (alpha and luma, inverted
//! or not), and every transform property, with Bézier easing, holds and curved motion paths. What a file uses
//! beyond that is listed in [`Animation::warnings`] and left out: mask expansion and feathering, effects, images,
//! text, expressions, and some shape modifiers.

use sprig_hash::FastMap;
use std::sync::Arc;

use sprig_dom::json::{self, Value};
use sprig_style::values::Color;

use crate::vector::{
    self, Dash, FillRule, IDENTITY, LineCap, LineJoin, Path, PathBuilder, PathStyle, Point, Polylines, Seg, Stroke,
    Transform,
};
use crate::{Brush, ClipOp, ClipPart, ClipPath, Cmd, PathGradient, Spread, Stop};

/// How deep precompositions may nest, and parent chains run, before the rest is dropped (a file that loops).
const MAX_DEPTH: u32 = 16;

/// The circle's Bézier constant: control points this far along the tangent, over the radius.
const KAPPA: f32 = 0.552_284_8;

/// A parsed Lottie animation.
#[derive(Clone, Debug)]
pub struct Animation {
    /// The composition's size, in its own units.
    pub width: f32,
    pub height: f32,
    /// Frames per second.
    pub fps: f32,
    /// The first frame, and the frame after the last.
    pub in_point: f32,
    pub out_point: f32,
    layers: Vec<Layer>,
    comps: FastMap<String, Vec<Layer>>,
    /// What the file uses that isn't drawn, once each.
    pub warnings: Vec<String>,
    /// Which parse it came from (its clones share it), for [`Scratch`] to know its frames by.
    id: u64,
}

/// The id of the next animation parsed.
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Animation {
    /// Parses a Lottie JSON file.
    pub fn parse(text: &str) -> Result<Animation, String> {
        let v = json::parse(text).map_err(|e| format!("not JSON: {e}"))?;
        let num = |k: &str| v.at(k).as_f32().filter(|n| n.is_finite());
        let (Some(width), Some(height), Some(fps)) = (num("w"), num("h"), num("fr")) else {
            return Err("not a Lottie file: it needs `w`, `h` and `fr`".into());
        };
        if !(width > 0.0 && height > 0.0 && fps > 0.0) {
            return Err("a Lottie file's `w`, `h` and `fr` must be positive".into());
        }
        let mut w = Warnings::default();
        let top = layers(v.at("layers"), &mut w);
        let mut comps = FastMap::default();
        for a in v.at("assets").items() {
            match (a.at("id").as_str(), a.get("layers")) {
                (Some(id), Some(l)) => {
                    comps.insert(id.to_string(), layers(l, &mut w));
                }
                _ if a.get("p").is_some() => w.add("images aren't drawn"),
                _ => {}
            }
        }
        Ok(Animation {
            width,
            height,
            fps,
            in_point: num("ip").unwrap_or(0.0),
            out_point: num("op").unwrap_or(0.0),
            layers: top,
            comps,
            warnings: w.0,
            id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        })
    }

    /// How long it plays once, in seconds.
    pub fn duration(&self) -> f64 {
        f64::from((self.out_point - self.in_point).max(0.0) / self.fps)
    }

    /// The frame shown `seconds` after it starts: looping, or holding the last frame.
    pub fn frame_at(&self, seconds: f64, looping: bool) -> f32 {
        let frames = f64::from((self.out_point - self.in_point).max(0.0));
        let mut f = seconds.max(0.0) * f64::from(self.fps);
        if looping && frames > 0.0 {
            // The loops gone round, dropped by a conversion rather than `%`, which is a call into a software
            // fmod for every element drawn.
            let r = f - (f / frames) as u64 as f64 * frames;
            f = if r >= frames {
                r - frames
            } else if r < 0.0 {
                r + frames
            } else {
                r
            };
        } else {
            // Just before the out point, so what ends there is still drawn.
            f = f.min((frames - 1e-3).max(0.0));
        }
        self.in_point + f as f32
    }

    /// Draws frame `frame`, with `to_page` mapping the composition's coordinates to the page.
    pub fn draw(&self, frame: f32, to_page: &Transform, out: &mut Vec<Cmd>) {
        self.draw_with(frame, to_page, out, &mut Scratch::default());
    }

    /// [`Animation::draw`] with working memory kept from earlier frames, so drawing allocates little or nothing.
    /// Each frame is drawn through `to_page` without its translation, kept, and moved into place: copies of the
    /// animation drawn at the same frame and size (a list of spinners) draw it once.
    pub fn draw_with(&self, frame: f32, to_page: &Transform, out: &mut Vec<Cmd>, scratch: &mut Scratch) {
        let k = self.drawn(frame, to_page, scratch);
        let by = [to_page[4], to_page[5]];
        out.extend(scratch.drawn[k].cmds.iter().map(|c| moved(c, by)));
    }

    /// How many commands [`Animation::draw_with`] draws for frame `frame` through `to_page`.
    pub fn drawn_len(&self, frame: f32, to_page: &Transform, scratch: &mut Scratch) -> usize {
        let k = self.drawn(frame, to_page, scratch);
        scratch.drawn[k].cmds.len()
    }

    /// Draws frame `frame` through `to_page` as [`Animation::draw_with`] would, over `into`, which holds as many
    /// commands as it draws (see [`Animation::drawn_len`]), none of them glyphs: what's unchanged stays, paths it
    /// held keep their memory, and `changed` is called with the index of each command that changed. Returns
    /// false, changing nothing, when `into` holds a different number.
    pub fn draw_in_place(
        &self,
        frame: f32,
        to_page: &Transform,
        into: &mut [Cmd],
        scratch: &mut Scratch,
        mut changed: impl FnMut(usize),
    ) -> bool {
        let k = self.drawn(frame, to_page, scratch);
        let Scratch { drawn, work, .. } = scratch;
        let cmds = &drawn[k].cmds;
        if cmds.len() != into.len() {
            return false;
        }
        let by = [to_page[4], to_page[5]];
        for (i, (to, c)) in into.iter_mut().zip(cmds).enumerate() {
            if place(to, c, by, work) {
                changed(i);
            }
        }
        true
    }

    /// The index in `scratch` of frame `frame` drawn through `to_page` without its translation, drawn now unless
    /// it's the one kept for this animation.
    fn drawn(&self, frame: f32, to_page: &Transform, scratch: &mut Scratch) -> usize {
        let (w, h) = (self.width, self.height);
        let linear = [to_page[0], to_page[1], to_page[2], to_page[3], 0.0, 0.0];
        let key = [frame, w, h, linear[0], linear[1], linear[2], linear[3]].map(f32::to_bits);
        match scratch.drawn.iter().position(|d| d.id == self.id) {
            Some(k) if scratch.drawn[k].key == key => k,
            found => {
                let k = found.unwrap_or_else(|| {
                    if scratch.drawn.len() < DRAWN {
                        scratch.drawn.push(Drawn::default());
                        scratch.drawn.len() - 1
                    } else {
                        let k = scratch.next_drawn;
                        scratch.next_drawn = (k + 1) % DRAWN;
                        k
                    }
                });
                let mut old = std::mem::take(&mut scratch.drawn[k].cmds);
                let mut cmds = std::mem::take(&mut scratch.spare_cmds);
                scratch.frame = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(|p| vector::apply(&linear, p));
                self.draw_comp(&self.layers, frame, &linear, 1.0, 0, &mut cmds, scratch);
                // A path drawn just as the last frame drew it is that frame's: lists holding both then compare
                // it by identity, once per copy of the animation, instead of point by point.
                if found == Some(k) {
                    for (new, was) in cmds.iter_mut().zip(&old) {
                        if let (Cmd::Path { path, .. }, Cmd::Path { path: last, .. }) = (new, was)
                            && !Arc::ptr_eq(path, last)
                            && **path == **last
                        {
                            let fresh = std::mem::replace(path, Arc::clone(last));
                            recycle(&mut scratch.work.paths, fresh);
                        }
                    }
                }
                for c in old.drain(..) {
                    recycle_cmd(&mut scratch.work, c);
                }
                scratch.spare_cmds = old;
                scratch.drawn[k] = Drawn { id: self.id, key, cmds };
                k
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_comp(
        &self,
        layers: &[Layer],
        f: f32,
        base: &Transform,
        opacity: f32,
        depth: u32,
        out: &mut Vec<Cmd>,
        sc: &mut Scratch,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        // This composition's layers' transforms, after the ones of the compositions it's in.
        let at = sc.worlds.len();
        sc.worlds.resize(at + layers.len(), None);
        // The first layer is on top.
        for (i, layer) in layers.iter().enumerate().rev() {
            if layer.hidden || layer.matte || !(layer.ip <= f && f < layer.op) {
                continue;
            }
            // A track matte: the layer it names (or the one above it) is a mask over it.
            let source = layer.track.and_then(|_| match layer.matte_parent {
                Some(p) => layers.iter().position(|l| l.ind == Some(p)),
                None => i.checked_sub(1),
            });
            match (layer.track, source.filter(|&s| s != i)) {
                (Some((luminance, inverted)), Some(s)) => {
                    out.push(Cmd::PushMask { luminance, inverted });
                    self.draw_layer(layers, s, f, base, opacity, depth, at, out, sc);
                    out.push(Cmd::MaskContent);
                    self.draw_layer(layers, i, f, base, opacity, depth, at, out, sc);
                    out.push(Cmd::PopMask);
                }
                _ => self.draw_layer(layers, i, f, base, opacity, depth, at, out, sc),
            }
        }
        sc.worlds.truncate(at);
    }

    /// Draws layer `i` of a composition at its frame `f`, when it's showing; `at` is where the composition's
    /// layers' transforms start in the scratch's.
    #[allow(clippy::too_many_arguments)]
    fn draw_layer(
        &self,
        layers: &[Layer],
        i: usize,
        f: f32,
        base: &Transform,
        opacity: f32,
        depth: u32,
        at: usize,
        out: &mut Vec<Cmd>,
        sc: &mut Scratch,
    ) {
        let layer = &layers[i];
        if !(layer.ip <= f && f < layer.op) {
            return;
        }
        let lf = layer.local(f);
        let o = opacity * layer.ks.o.get(lf, 100.0) / 100.0;
        if o <= 0.0 {
            return;
        }
        let world = vector::concat(base, &world(layers, i, f, &mut sc.worlds[at..], 0));
        let masked = !layer.masks.is_empty() && push_masks(&layer.masks, lf, &world, out, sc);
        match &layer.content {
            Content::Shapes(items) => draw_shapes(items, lf, &world, o, out, sc),
            Content::Precomp { id, remap } => {
                if let Some(comp) = self.comps.get(id) {
                    let cf = remap.as_ref().map_or(lf, |t| t.get(lf, 0.0) * self.fps);
                    self.draw_comp(comp, cf, &world, o, depth + 1, out, sc);
                }
            }
            Content::Solid { color, rect } => {
                let c = color.with_alpha(color.a * o);
                if !c.is_transparent() {
                    out.push(Cmd::Path {
                        path: Arc::clone(rect),
                        transform: world,
                        style: PathStyle::Fill(FillRule::NonZero),
                        brush: Brush::Solid(c),
                    });
                }
            }
            Content::Null => {}
        }
        if masked {
            out.push(Cmd::PopClip);
        }
    }
}

/// Working memory for drawing frames, kept between them: see [`Animation::draw_with`]. Paths drawn earlier that
/// nothing holds any more ([`Scratch::recycle`]) are filled again for the next frame's.
#[derive(Clone, Debug, Default)]
pub struct Scratch {
    /// The composition's corners on the page: what a mask that starts full, or is inverted, reaches to.
    frame: [Point; 4],
    worlds: Vec<Option<Transform>>,
    geoms: Vec<Geom>,
    /// Always empty between frames: its memory is reused for each frame's paints, which borrow the animation.
    paints: Vec<Paint<'static>>,
    work: Work,
    /// The last frame drawn of each of the last few animations, the oldest replaced first.
    drawn: Vec<Drawn>,
    next_drawn: usize,
    /// An emptied frame's command list, to draw the next new frame into.
    spare_cmds: Vec<Cmd>,
}

/// A frame of an animation drawn without being moved into place: the animation's id, the frame, its size and
/// the transform it was drawn through (as bits), and what it drew.
#[derive(Clone, Debug, Default)]
struct Drawn {
    id: u64,
    key: [u32; 7],
    cmds: Vec<Cmd>,
}

/// How many animations a [`Scratch`] keeps a frame of.
const DRAWN: usize = 8;

/// `c` moved by `by` on the page.
fn moved(c: &Cmd, [x, y]: [f32; 2]) -> Cmd {
    let t = |t: &Transform| [t[0], t[1], t[2], t[3], t[4] + x, t[5] + y];
    match c {
        Cmd::Path {
            path,
            transform,
            style,
            brush,
        } => Cmd::Path {
            path: Arc::clone(path),
            transform: t(transform),
            style: style.clone(),
            // A gradient is in the path's own coordinates, which don't move.
            brush: brush.clone(),
        },
        Cmd::PushClipPath(c) => Cmd::PushClipPath(ClipPath {
            parts: Arc::clone(&c.parts),
            transform: t(&c.transform),
        }),
        c => {
            debug_assert!(
                matches!(c, Cmd::PopClip | Cmd::PushMask { .. } | Cmd::MaskContent | Cmd::PopMask),
                "an animation drew {c:?}, which isn't moved"
            );
            c.clone()
        }
    }
}

/// Makes `to` what [`moved`] makes of `c`, changing only what differs and keeping a path it held in `paths`
/// when it holds another now; returns whether it changed.
fn place(to: &mut Cmd, c: &Cmd, [x, y]: [f32; 2], work: &mut Work) -> bool {
    let t = |t: &Transform| [t[0], t[1], t[2], t[3], t[4] + x, t[5] + y];
    match (to, c) {
        (
            Cmd::Path {
                path,
                transform,
                style,
                brush,
            },
            Cmd::Path {
                path: p,
                transform: pt,
                style: ps,
                brush: pb,
            },
        ) => {
            let pt = t(pt);
            let mut changed = false;
            if !Arc::ptr_eq(path, p) && **path != **p {
                recycle(&mut work.paths, std::mem::replace(path, Arc::clone(p)));
                changed = true;
            }
            if *transform != pt {
                *transform = pt;
                changed = true;
            }
            if style != ps {
                style.clone_from(ps);
                changed = true;
            }
            if brush != pb {
                *brush = pb.clone();
                changed = true;
            }
            changed
        }
        (to, c) => {
            let c = moved(c, [x, y]);
            if *to == c {
                return false;
            }
            recycle_cmd(work, std::mem::replace(to, c));
            true
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Work {
    /// Shapes flattened for trimming: each shape's runs, and its length.
    lines: Polylines,
    runs: Vec<std::ops::Range<usize>>,
    lengths: Vec<f32>,
    /// A gradient's values at a frame, and its stops' offsets.
    values: Vec<f32>,
    offsets: Vec<f32>,
    paths: Vec<Arc<Path>>,
    /// Spare mask lists, with the paths they held, to fill again with as many masks.
    clips: Vec<Arc<[ClipPart]>>,
    /// Shapes flattened for trimming in earlier trims, the oldest replaced first: a trim animates over shapes
    /// that mostly don't change, and copies of an animation draw the same ones.
    flats: Vec<Flat>,
    next_flat: usize,
}

/// A shape flattened for trimming: its path's key, the scale it was flattened for, the runs and their length.
#[derive(Clone, Debug, Default)]
struct Flat {
    key: u64,
    scale: f32,
    lines: Polylines,
    length: f32,
}

/// How many flattened shapes a [`Work`] keeps.
const FLATS: usize = 32;

/// How many spare paths a [`Scratch`] keeps.
const SPARE_PATHS: usize = 4096;

/// How many spare mask lists a [`Scratch`] keeps.
const SPARE_CLIPS: usize = 256;

impl Scratch {
    /// Keeps `path` to fill again, if nothing else holds it.
    pub fn recycle(&mut self, path: Arc<Path>) {
        recycle(&mut self.work.paths, path);
    }

    /// Keeps what `c` holds to fill again: its path or its clip's parts, if nothing else holds them.
    pub fn recycle_cmd(&mut self, c: Cmd) {
        recycle_cmd(&mut self.work, c);
    }
}

fn recycle_cmd(work: &mut Work, c: Cmd) {
    match c {
        Cmd::Path { path, .. } => recycle(&mut work.paths, path),
        Cmd::PushClipPath(ClipPath { mut parts, .. }) => {
            if work.clips.len() < SPARE_CLIPS && Arc::get_mut(&mut parts).is_some() {
                work.clips.push(parts);
            }
        }
        _ => {}
    }
}

/// Makes `path` the one `build` draws, in its own memory if nothing else holds it.
fn rebuild(path: &mut Arc<Path>, paths: &mut Vec<Arc<Path>>, build: impl FnOnce(&mut PathBuilder)) {
    match Arc::get_mut(path) {
        Some(p) => {
            let mut b = PathBuilder::reuse(p);
            build(&mut b);
            b.finish_into(p);
        }
        None => *path = new_path(paths, build),
    }
}

fn recycle(paths: &mut Vec<Arc<Path>>, mut path: Arc<Path>) {
    if paths.len() < SPARE_PATHS && Arc::get_mut(&mut path).is_some() {
        paths.push(path);
    }
}

/// A path drawn by `build`, in a spare path's memory when there is one.
fn new_path(paths: &mut Vec<Arc<Path>>, build: impl FnOnce(&mut PathBuilder)) -> Arc<Path> {
    if let Some(mut spare) = paths.pop()
        && let Some(p) = Arc::get_mut(&mut spare)
    {
        let mut b = PathBuilder::reuse(p);
        build(&mut b);
        b.finish_into(p);
        return spare;
    }
    let mut b = PathBuilder::new();
    build(&mut b);
    Arc::new(b.finish())
}

/// An empty vector's memory, for items of another lifetime.
fn reuse<'a, 'b>(mut v: Vec<Paint<'a>>) -> Vec<Paint<'b>> {
    v.clear();
    // Collecting from a vector's own iterator into a vector of the same layout reuses its memory.
    v.into_iter().map(|_| unreachable!("the vector is empty")).collect()
}

/// Opens the clip a layer's masks make at its frame `f`, with `world` its transform to the page. Masks combine in
/// order, from nothing when the first adds and from everything (the composition's frame) otherwise.
fn push_masks(masks: &[Mask], f: f32, world: &Transform, out: &mut Vec<Cmd>, sc: &mut Scratch) -> bool {
    let full = masks[0].op != ClipOp::Union;
    // The frame, in the layer's coordinates. Under a first mask that adds, it only marks how far an inverted one
    // reaches.
    let corners = if full || masks.iter().any(|m| m.inverted) {
        let Some(inv) = vector::invert(world) else {
            return false;
        };
        Some(sc.frame.map(|p| vector::apply(&inv, p)))
    } else {
        None
    };
    // A spare list of as many parts, whose paths are drawn again in their own memory, or a new one.
    let n = masks.len() + usize::from(corners.is_some());
    let mut parts = match sc
        .work
        .clips
        .iter_mut()
        .rposition(|p| p.len() == n && Arc::get_mut(p).is_some())
    {
        Some(k) => sc.work.clips.swap_remove(k),
        None => (0..n)
            .map(|_| ClipPart::new(Arc::default(), FillRule::NonZero))
            .collect(),
    };
    let slots = Arc::make_mut(&mut parts);
    let (first, rest) = slots.split_at_mut(n - masks.len());
    if let (Some(corners), [part]) = (corners, first) {
        rebuild(&mut part.path, &mut sc.work.paths, |b| b.polyline(&corners, true));
        part.rule = FillRule::NonZero;
        part.op = ClipOp::Union;
        part.inverted = false;
        part.alpha = if full { 1.0 } else { 0.0 };
    }
    for (part, m) in rest.iter_mut().zip(masks) {
        rebuild(&mut part.path, &mut sc.work.paths, |b| m.shape.build(f, false, b));
        part.rule = FillRule::NonZero;
        part.op = m.op;
        part.inverted = m.inverted;
        part.alpha = (opt(&m.opacity, f, 100.0) / 100.0).clamp(0.0, 1.0);
    }
    out.push(Cmd::PushClipPath(ClipPath {
        parts,
        transform: *world,
    }));
    true
}

/// Layer `i`'s transform to its composition at comp frame `f`, through its parents.
fn world(layers: &[Layer], i: usize, f: f32, worlds: &mut [Option<Transform>], depth: u32) -> Transform {
    if let Some(t) = worlds[i] {
        return t;
    }
    let layer = &layers[i];
    let local = layer.ks.matrix(layer.local(f));
    let parent = layer
        .parent
        .and_then(|p| layers.iter().position(|l| l.ind == Some(p)))
        .filter(|&p| p != i && depth < MAX_DEPTH);
    let t = match parent {
        Some(p) => vector::concat(&world(layers, p, f, worlds, depth + 1), &local),
        None => local,
    };
    worlds[i] = Some(t);
    t
}

/// Each warning once.
#[derive(Default)]
struct Warnings(Vec<String>);

impl Warnings {
    fn add(&mut self, w: &str) {
        if !self.0.iter().any(|x| x == w) {
            self.0.push(w.to_string());
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Animated values.

/// A number, or each number of an array.
fn nums(v: &Value) -> Vec<f32> {
    match v {
        Value::Number(n) => vec![*n as f32],
        Value::Array(a) => a.iter().filter_map(Value::as_f32).collect(),
        _ => Vec::new(),
    }
}

fn pair(v: &Value) -> Option<Point> {
    let n = nums(v);
    (n.len() >= 2).then(|| [n[0], n[1]])
}

/// A keyframe's easing handle, x and y per dimension (the last repeats).
#[derive(Clone, Debug, Default)]
struct Handle {
    x: Vec<f32>,
    y: Vec<f32>,
}

impl Handle {
    fn parse(v: &Value) -> Handle {
        Handle {
            x: nums(v.at("x")),
            y: nums(v.at("y")),
        }
    }

    fn at(&self, d: usize, default: f32) -> (f32, f32) {
        let pick = |v: &[f32]| v.get(d).or(v.last()).copied().unwrap_or(default);
        (pick(&self.x), pick(&self.y))
    }
}

/// How far along a keyframe segment at progress `p`, through the easing curve from (0, 0) to (1, 1) with control
/// points `o` and `i`.
fn ease(o: (f32, f32), i: (f32, f32), p: f32) -> f32 {
    if p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return 1.0;
    }
    let (x1, y1, x2, y2) = (o.0.clamp(0.0, 1.0), o.1, i.0.clamp(0.0, 1.0), i.1);
    if (x1 - y1).abs() < 1e-6 && (x2 - y2).abs() < 1e-6 {
        return p;
    }
    let bez = |a: f32, b: f32, u: f32| {
        let v = 1.0 - u;
        3.0 * v * v * u * a + 3.0 * v * u * u * b + u * u * u
    };
    let slope = |a: f32, b: f32, u: f32| {
        let v = 1.0 - u;
        3.0 * v * v * a + 6.0 * v * u * (b - a) + 3.0 * u * u * (1.0 - b)
    };
    // Newton's method, then bisection where it stalls.
    let mut u = p;
    for _ in 0..8 {
        let x = bez(x1, x2, u) - p;
        if x.abs() < 1e-6 {
            return bez(y1, y2, u);
        }
        let d = slope(x1, x2, u);
        if d.abs() < 1e-6 {
            break;
        }
        u = (u - x / d).clamp(0.0, 1.0);
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    u = p;
    for _ in 0..40 {
        let x = bez(x1, x2, u);
        if (x - p).abs() < 1e-6 {
            break;
        }
        if x < p {
            lo = u;
        } else {
            hi = u;
        }
        u = (lo + hi) / 2.0;
    }
    bez(y1, y2, u)
}

/// A keyframe: its time, its value, and how it goes on to the next.
#[derive(Clone, Debug)]
struct Key {
    t: f32,
    s: Vec<f32>,
    /// The value it goes to, in files that give it here instead of as the next key's start.
    e: Option<Vec<f32>>,
    hold: bool,
    o: Handle,
    i: Handle,
    /// A motion path's tangents, out of this key and into the next, relative to their ends.
    to: Option<Point>,
    ti: Option<Point>,
}

/// An animatable property: one value, or keyframes.
#[derive(Clone, Debug)]
enum Prop {
    Static(Vec<f32>),
    Keys(Vec<Key>),
}

fn is_hold(k: &Value) -> bool {
    k.at("h").as_f64() == Some(1.0) || k.at("h").as_bool() == Some(true)
}

fn keyframes(k: &Value) -> bool {
    k.items().first().is_some_and(|f| f.get("t").is_some())
}

impl Prop {
    /// `{"a": 0, "k": value}` or `{"a": 1, "k": [keyframes]}` (or a bare value).
    fn parse(v: &Value, w: &mut Warnings) -> Option<Prop> {
        if v.is_null() {
            return None;
        }
        if v.at("x").as_str().is_some() {
            w.add("expressions are ignored");
        }
        let k = v.get("k").unwrap_or(v);
        if !keyframes(k) {
            let n = nums(k);
            return (!n.is_empty()).then_some(Prop::Static(n));
        }
        let mut keys: Vec<Key> = k
            .items()
            .iter()
            .filter_map(|f| {
                Some(Key {
                    t: f.at("t").as_f32()?,
                    s: nums(f.at("s")),
                    e: f.get("e").map(nums),
                    hold: is_hold(f),
                    o: Handle::parse(f.at("o")),
                    i: Handle::parse(f.at("i")),
                    to: pair(f.at("to")),
                    ti: pair(f.at("ti")),
                })
            })
            .collect();
        keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        match keys.len() {
            0 => None,
            1 => Some(Prop::Static(std::mem::take(&mut keys[0].s))),
            _ => Some(Prop::Keys(keys)),
        }
    }

    /// The value at frame `f` into `out`, a dimension at a time; dimensions it doesn't have keep what's there.
    fn value(&self, f: f32, out: &mut [f32]) {
        let copy = |v: &[f32], out: &mut [f32]| {
            for (o, x) in out.iter_mut().zip(v) {
                *o = *x;
            }
        };
        let keys = match self {
            Prop::Static(v) => return copy(v, out),
            Prop::Keys(k) => k,
        };
        if f <= keys[0].t {
            return copy(&keys[0].s, out);
        }
        let n = keys.len();
        let i = keys.partition_point(|k| k.t <= f);
        if i >= n {
            let last = &keys[n - 1];
            return match (&keys[n - 2].e, last.s.is_empty()) {
                (Some(e), true) => copy(e, out),
                _ => copy(&last.s, out),
            };
        }
        let (a, b) = (&keys[i - 1], &keys[i]);
        let end: &[f32] = match &a.e {
            Some(e) if !e.is_empty() => e,
            _ => &b.s,
        };
        if a.hold || end.is_empty() {
            return copy(&a.s, out);
        }
        let span = b.t - a.t;
        let p = if span > 0.0 { (f - a.t) / span } else { 1.0 };
        let dims = out.len().min(a.s.len()).min(end.len());
        let mut d0 = 0;
        if let (Some(to), Some(ti)) = (a.to, a.ti)
            && dims >= 2
            && (to != [0.0; 2] || ti != [0.0; 2])
        {
            // Along the curved motion path, by distance.
            let e = ease(a.o.at(0, 0.0), a.i.at(0, 1.0), p);
            let s = [a.s[0], a.s[1]];
            let z = [end[0], end[1]];
            [out[0], out[1]] = along_cubic(s, [s[0] + to[0], s[1] + to[1]], [z[0] + ti[0], z[1] + ti[1]], z, e);
            d0 = 2;
        }
        for d in d0..dims {
            let e = ease(a.o.at(d, 0.0), a.i.at(d, 1.0), p);
            out[d] = a.s[d] + (end[d] - a.s[d]) * e;
        }
    }

    /// The first dimension at `f`.
    fn get(&self, f: f32, default: f32) -> f32 {
        let mut v = [default];
        self.value(f, &mut v);
        v[0]
    }

    fn get2(&self, f: f32, default: [f32; 2]) -> [f32; 2] {
        let mut v = default;
        self.value(f, &mut v);
        v
    }
}

/// An optional property's value, or the default.
fn opt(p: &Option<Prop>, f: f32, default: f32) -> f32 {
    p.as_ref().map_or(default, |p| p.get(f, default))
}

fn opt2(p: &Option<Prop>, f: f32, default: [f32; 2]) -> [f32; 2] {
    p.as_ref().map_or(default, |p| p.get2(f, default))
}

/// The point a fraction `e` of the way along a cubic Bézier, by length.
fn along_cubic(p0: Point, p1: Point, p2: Point, p3: Point, e: f32) -> Point {
    const N: usize = 24;
    let at = |u: f32| {
        let v = 1.0 - u;
        let (a, b, c, d) = (v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u);
        [
            a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0],
            a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1],
        ]
    };
    let mut pts = [[0.0; 2]; N + 1];
    let mut len = [0.0f32; N + 1];
    pts[0] = p0;
    for k in 1..=N {
        pts[k] = at(k as f32 / N as f32);
        len[k] = len[k - 1] + (pts[k][0] - pts[k - 1][0]).hypot(pts[k][1] - pts[k - 1][1]);
    }
    let target = e.clamp(0.0, 1.0) * len[N];
    if len[N] <= 0.0 {
        return at(e);
    }
    let k = len.partition_point(|&l| l < target).clamp(1, N);
    let seg = len[k] - len[k - 1];
    let t = if seg > 0.0 { (target - len[k - 1]) / seg } else { 0.0 };
    [
        pts[k - 1][0] + (pts[k][0] - pts[k - 1][0]) * t,
        pts[k - 1][1] + (pts[k][1] - pts[k - 1][1]) * t,
    ]
}

// ---------------------------------------------------------------------------------------------------------------
// Shapes.

/// A Bézier path as Lottie writes one: vertices, with in and out tangents relative to them.
#[derive(Clone, Debug, Default, PartialEq)]
struct Bez {
    closed: bool,
    v: Vec<Point>,
    i: Vec<Point>,
    o: Vec<Point>,
}

impl Bez {
    fn parse(v: &Value) -> Option<Bez> {
        // A keyframe holds its shape in a one-item array.
        let v = match v {
            Value::Array(a) => a.first()?,
            v => v,
        };
        let pts = |k: &str| -> Vec<Point> { v.at(k).items().iter().filter_map(pair).collect() };
        let vs = pts("v");
        let (mut i, mut o) = (pts("i"), pts("o"));
        i.resize(vs.len(), [0.0; 2]);
        o.resize(vs.len(), [0.0; 2]);
        Some(Bez {
            closed: v.at("c").as_bool().unwrap_or(false),
            v: vs,
            i,
            o,
        })
    }

    fn path(&self, reversed: bool, b: &mut PathBuilder) {
        emit(
            self.closed,
            self.v.len(),
            reversed,
            |k| (self.v[k], self.i[k], self.o[k]),
            b,
        );
    }
}

/// Draws a Bézier path of `n` vertices, `get(k)` giving vertex `k` and its in and out tangents (relative to it).
/// `reversed` draws it the other way round from the same start, as `"d": 3` asks.
fn emit(closed: bool, n: usize, reversed: bool, get: impl Fn(usize) -> (Point, Point, Point), b: &mut PathBuilder) {
    if n == 0 {
        return;
    }
    let vertex = |j: usize| {
        if reversed {
            let (v, i, o) = get(if closed { (n - j) % n } else { n - 1 - j });
            (v, o, i)
        } else {
            get(j)
        }
    };
    b.move_to(vertex(0).0);
    let seg = |b: &mut PathBuilder, j: usize, k: usize| {
        let ((p, _, c1), (q, c2, _)) = (vertex(j), vertex(k));
        if c1 == [0.0; 2] && c2 == [0.0; 2] {
            b.line_to(q);
        } else {
            b.cubic_to([p[0] + c1[0], p[1] + c1[1]], [q[0] + c2[0], q[1] + c2[1]], q);
        }
    };
    for j in 1..n {
        seg(b, j - 1, j);
    }
    if closed {
        seg(b, n - 1, 0);
        b.close();
    }
}

#[derive(Clone, Debug)]
struct ShapeKey {
    t: f32,
    s: Option<Bez>,
    e: Option<Bez>,
    hold: bool,
    o: Handle,
    i: Handle,
}

/// An animatable path.
#[derive(Clone, Debug)]
enum ShapeProp {
    Static(Bez),
    Keys(Vec<ShapeKey>),
}

impl ShapeProp {
    fn parse(v: &Value) -> Option<ShapeProp> {
        let k = v.get("k")?;
        if !keyframes(k) {
            return Bez::parse(k).map(ShapeProp::Static);
        }
        let keys: Vec<ShapeKey> = k
            .items()
            .iter()
            .filter_map(|f| {
                Some(ShapeKey {
                    t: f.at("t").as_f32()?,
                    s: f.get("s").and_then(Bez::parse),
                    e: f.get("e").and_then(Bez::parse),
                    hold: is_hold(f),
                    o: Handle::parse(f.at("o")),
                    i: Handle::parse(f.at("i")),
                })
            })
            .collect();
        (!keys.is_empty()).then_some(ShapeProp::Keys(keys))
    }

    /// Draws the path at frame `f`.
    fn build(&self, f: f32, reversed: bool, b: &mut PathBuilder) {
        let keys = match self {
            ShapeProp::Static(bez) => return bez.path(reversed, b),
            ShapeProp::Keys(k) => k,
        };
        let i = keys.partition_point(|k| k.t <= f);
        let held = if i == 0 {
            keys[0].s.as_ref()
        } else if i >= keys.len() {
            keys[keys.len() - 1]
                .s
                .as_ref()
                .or_else(|| keys.len().checked_sub(2).and_then(|p| keys[p].e.as_ref()))
        } else {
            None
        };
        if i == 0 || i >= keys.len() {
            if let Some(bez) = held {
                bez.path(reversed, b);
            }
            return;
        }
        let (a, z) = (&keys[i - 1], &keys[i]);
        let Some(s) = &a.s else { return };
        let end = a.e.as_ref().or(z.s.as_ref()).filter(|e| e.v.len() == s.v.len());
        let Some(end) = end.filter(|_| !a.hold) else {
            return s.path(reversed, b);
        };
        let span = z.t - a.t;
        let p = if span > 0.0 { (f - a.t) / span } else { 1.0 };
        let e = ease(a.o.at(0, 0.0), a.i.at(0, 1.0), p);
        let mix = |p: Point, q: Point| [p[0] + (q[0] - p[0]) * e, p[1] + (q[1] - p[1]) * e];
        let get = |k: usize| (mix(s.v[k], end.v[k]), mix(s.i[k], end.i[k]), mix(s.o[k], end.o[k]));
        emit(s.closed, s.v.len(), reversed, get, b);
    }
}

/// A geometry item: what it is, and whether it's drawn the other way round (`"d": 3`).
#[derive(Clone, Debug)]
enum Geo {
    Path(ShapeProp),
    Rect {
        p: Option<Prop>,
        s: Option<Prop>,
        r: Option<Prop>,
    },
    Ellipse {
        p: Option<Prop>,
        s: Option<Prop>,
    },
    Star {
        star: bool,
        points: Option<Prop>,
        p: Option<Prop>,
        r: Option<Prop>,
        ir: Option<Prop>,
        or: Option<Prop>,
    },
}

impl Geo {
    /// Whether it's the same at every frame.
    fn is_static(&self) -> bool {
        let fixed = |p: &Option<Prop>| !matches!(p, Some(Prop::Keys(_)));
        match self {
            Geo::Path(s) => matches!(s, ShapeProp::Static(_)),
            Geo::Rect { p, s, r } => fixed(p) && fixed(s) && fixed(r),
            Geo::Ellipse { p, s } => fixed(p) && fixed(s),
            Geo::Star {
                points, p, r, ir, or, ..
            } => [points, p, r, ir, or].into_iter().all(fixed),
        }
    }

    /// Draws the shape at frame `f`.
    fn build(&self, f: f32, reversed: bool, b: &mut PathBuilder) {
        let z = [0.0; 2];
        match self {
            Geo::Path(s) => s.build(f, reversed, b),
            Geo::Rect { p, s, r } => {
                let [x, y] = opt2(p, f, [0.0; 2]);
                let [w, h] = opt2(s, f, [0.0; 2]);
                let (w2, h2) = (w / 2.0, h / 2.0);
                let r = opt(r, f, 0.0).max(0.0).min(w2).min(h2);
                // From the top right, clockwise.
                let (l, t, rt, bt) = (x - w2, y - h2, x + w2, y + h2);
                if r <= 0.0 {
                    let v = [[rt, t], [rt, bt], [l, bt], [l, t]];
                    return emit(true, 4, reversed, |k| (v[k], z, z), b);
                }
                let k = r * KAPPA;
                let v = [
                    [rt, t + r],
                    [rt, bt - r],
                    [rt - r, bt],
                    [l + r, bt],
                    [l, bt - r],
                    [l, t + r],
                    [l + r, t],
                    [rt - r, t],
                ];
                let i = [[0.0, -k], z, [k, 0.0], z, [0.0, k], z, [-k, 0.0], z];
                let o = [z, [0.0, k], z, [-k, 0.0], z, [0.0, -k], z, [k, 0.0]];
                emit(true, 8, reversed, |n| (v[n], i[n], o[n]), b);
            }
            Geo::Ellipse { p, s } => {
                let [x, y] = opt2(p, f, [0.0; 2]);
                let [w, h] = opt2(s, f, [0.0; 2]);
                let (rx, ry) = (w / 2.0, h / 2.0);
                let (kx, ky) = (rx * KAPPA, ry * KAPPA);
                // From the top, clockwise.
                let v = [[x, y - ry], [x + rx, y], [x, y + ry], [x - rx, y]];
                let i = [[-kx, 0.0], [0.0, -ky], [kx, 0.0], [0.0, ky]];
                let o = [[kx, 0.0], [0.0, ky], [-kx, 0.0], [0.0, -ky]];
                emit(true, 4, reversed, |n| (v[n], i[n], o[n]), b);
            }
            Geo::Star {
                star,
                points,
                p,
                r,
                ir,
                or,
            } => {
                let n = opt(points, f, 5.0).round().clamp(3.0, 100.0) as usize;
                let [x, y] = opt2(p, f, [0.0; 2]);
                let turn = opt(r, f, 0.0).to_radians() - std::f32::consts::FRAC_PI_2;
                let (outer, inner) = (opt(or, f, 0.0), opt(ir, f, 0.0));
                let count = if *star { 2 * n } else { n };
                let step = std::f32::consts::TAU / count as f32;
                let vertex = |k: usize| {
                    let rad = if *star && k % 2 == 1 { inner } else { outer };
                    let a = turn + step * k as f32;
                    ([x + rad * a.cos(), y + rad * a.sin()], z, z)
                };
                emit(true, count, reversed, vertex, b);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The model.

/// Transform properties, of a layer or a group.
#[derive(Clone, Debug)]
struct Xform {
    a: Option<Prop>,
    /// Position, or its x and y apart.
    p: Option<Prop>,
    px: Option<Prop>,
    py: Option<Prop>,
    s: Option<Prop>,
    r: Option<Prop>,
    o: Prop,
    sk: Option<Prop>,
    sa: Option<Prop>,
}

impl Xform {
    fn parse(v: &Value, w: &mut Warnings) -> Xform {
        let p = v.at("p");
        let split = p.at("s").as_bool() == Some(true);
        Xform {
            a: Prop::parse(v.at("a"), w),
            p: if split { None } else { Prop::parse(p, w) },
            px: if split { Prop::parse(p.at("x"), w) } else { None },
            py: if split { Prop::parse(p.at("y"), w) } else { None },
            s: Prop::parse(v.at("s"), w),
            r: Prop::parse(v.at("r"), w).or_else(|| Prop::parse(v.at("rz"), w)),
            o: Prop::parse(v.at("o"), w).unwrap_or(Prop::Static(vec![100.0])),
            sk: Prop::parse(v.at("sk"), w),
            sa: Prop::parse(v.at("sa"), w),
        }
    }

    /// The matrix at frame `f`: from the anchor point, scaled, skewed, turned, then to the position.
    fn matrix(&self, f: f32) -> Transform {
        let [ax, ay] = opt2(&self.a, f, [0.0; 2]);
        let [px, py] = match &self.p {
            Some(p) => p.get2(f, [0.0; 2]),
            None => [opt(&self.px, f, 0.0), opt(&self.py, f, 0.0)],
        };
        let [sx, sy] = opt2(&self.s, f, [100.0; 2]).map(|v| v / 100.0);
        let rot = |deg: f32| {
            let (s, c) = deg.to_radians().sin_cos();
            [c, s, -s, c, 0.0, 0.0]
        };
        let mut m: Transform = [sx, 0.0, 0.0, sy, -ax * sx, -ay * sy];
        let sk = opt(&self.sk, f, 0.0);
        if sk != 0.0 {
            let sa = opt(&self.sa, f, 0.0);
            let shear = [1.0, 0.0, -sk.to_radians().tan(), 1.0, 0.0, 0.0];
            m = vector::concat(&rot(-sa), &vector::concat(&shear, &vector::concat(&rot(sa), &m)));
        }
        let r = opt(&self.r, f, 0.0);
        if r != 0.0 {
            m = vector::concat(&rot(r), &m);
        }
        m[4] += px;
        m[5] += py;
        m
    }
}

#[derive(Clone, Debug)]
enum Content {
    Null,
    Shapes(Vec<Item>),
    Precomp {
        id: String,
        remap: Option<Prop>,
    },
    /// A solid's color, and its rectangle, made once.
    Solid {
        color: Color,
        rect: Arc<Path>,
    },
}

#[derive(Clone, Debug)]
struct Layer {
    ind: Option<i64>,
    parent: Option<i64>,
    ip: f32,
    op: f32,
    st: f32,
    sr: f32,
    ks: Xform,
    hidden: bool,
    /// A track matte's source, which isn't drawn itself.
    matte: bool,
    /// The track matte over it: whether it's by luminance (or alpha), and inverted.
    track: Option<(bool, bool)>,
    /// The `ind` of its matte's source (`tp`), when it isn't the layer above.
    matte_parent: Option<i64>,
    /// Its masks, in order.
    masks: Vec<Mask>,
    content: Content,
}

/// A layer mask: a path in the layer's coordinates, combined with the masks before it.
#[derive(Clone, Debug)]
struct Mask {
    op: ClipOp,
    inverted: bool,
    shape: ShapeProp,
    opacity: Option<Prop>,
}

/// A layer's masks, leaving out those whose mode is none.
fn masks(v: &Value, w: &mut Warnings) -> Vec<Mask> {
    let mut out = Vec::new();
    for m in v.items() {
        let op = match m.at("mode").as_str().unwrap_or("a") {
            "a" | "l" => ClipOp::Union,
            "s" => ClipOp::Subtract,
            "i" | "d" => ClipOp::Intersect,
            "f" => ClipOp::Difference,
            _ => continue,
        };
        let Some(shape) = ShapeProp::parse(m.at("pt")) else {
            continue;
        };
        let expands = Prop::parse(m.at("x"), w).is_some_and(|x| matches!(x, Prop::Keys(_)) || x.get(0.0, 0.0) != 0.0);
        if expands {
            w.add("mask expansion isn't drawn");
        }
        if m.get("f")
            .is_some_and(|f| Prop::parse(f, w).is_some_and(|p| p.get(0.0, 0.0) != 0.0))
        {
            w.add("mask feathering isn't drawn");
        }
        out.push(Mask {
            op,
            inverted: m.at("inv").as_bool() == Some(true),
            shape,
            opacity: Prop::parse(m.at("o"), w),
        });
    }
    out
}

impl Layer {
    /// The layer's own frame at comp frame `f`.
    fn local(&self, f: f32) -> f32 {
        (f - self.st) / self.sr
    }
}

fn layers(v: &Value, w: &mut Warnings) -> Vec<Layer> {
    v.items().iter().filter_map(|l| layer(l, w)).collect()
}

fn layer(v: &Value, w: &mut Warnings) -> Option<Layer> {
    let ty = v.at("ty").as_f64()? as i64;
    let int = |k: &str| v.at(k).as_f64().map(|n| n as i64);
    let track = match int("tt") {
        None | Some(0) => None,
        Some(1) => Some((false, false)),
        Some(2) => Some((false, true)),
        Some(3) => Some((true, false)),
        Some(4) => Some((true, true)),
        Some(_) => {
            w.add("track matte modes other than alpha and luma aren't drawn");
            None
        }
    };
    if !v.at("ef").items().is_empty() {
        w.add("effects aren't drawn");
    }
    if v.at("ddd").as_f64() == Some(1.0) {
        w.add("3D layers are drawn flat");
    }
    let content = match ty {
        0 => Content::Precomp {
            id: v.at("refId").as_str().unwrap_or_default().to_string(),
            remap: Prop::parse(v.at("tm"), w),
        },
        1 => {
            let mut b = PathBuilder::new();
            let (w, h) = (v.at("sw").as_f32().unwrap_or(0.0), v.at("sh").as_f32().unwrap_or(0.0));
            b.rect(0.0, 0.0, w, h, 0.0, 0.0);
            Content::Solid {
                color: hex(v.at("sc").as_str().unwrap_or("#000000")),
                rect: Arc::new(b.finish()),
            }
        }
        4 => Content::Shapes(items(v.at("shapes"), w)),
        2 => {
            w.add("images aren't drawn");
            Content::Null
        }
        5 => {
            w.add("text layers aren't drawn");
            Content::Null
        }
        _ => Content::Null,
    };
    let sr = v.at("sr").as_f32().filter(|s| *s != 0.0).unwrap_or(1.0);
    Some(Layer {
        ind: int("ind"),
        parent: int("parent"),
        ip: v.at("ip").as_f32().unwrap_or(f32::NEG_INFINITY),
        op: v.at("op").as_f32().unwrap_or(f32::INFINITY),
        st: v.at("st").as_f32().unwrap_or(0.0),
        sr,
        ks: Xform::parse(v.at("ks"), w),
        hidden: v.at("hd").as_bool() == Some(true),
        matte: v.at("td").as_f64().is_some_and(|n| n != 0.0),
        track,
        matte_parent: int("tp"),
        masks: masks(v.at("masksProperties"), w),
        content,
    })
}

/// `#rrggbb`.
fn hex(s: &str) -> Color {
    u32::from_str_radix(s.trim_start_matches('#'), 16).map_or(Color::BLACK, Color::from_hex)
}

/// How a stroke is drawn.
#[derive(Clone, Debug)]
struct Line {
    w: Option<Prop>,
    cap: LineCap,
    join: LineJoin,
    miter: f32,
    /// Dash, gap and offset lengths in turn, as the file lists them.
    dash: Vec<(DashPart, Prop)>,
    /// The pattern, made once, when none of its lengths is animated: every frame shares it.
    still_dash: Option<Option<Arc<Dash>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DashPart {
    Dash,
    Gap,
    Offset,
}

impl Line {
    fn parse(v: &Value, w: &mut Warnings) -> Line {
        let mut line = Line {
            w: Prop::parse(v.at("w"), w),
            cap: match v.at("lc").as_f64() {
                Some(2.0) => LineCap::Round,
                Some(3.0) => LineCap::Square,
                _ => LineCap::Butt,
            },
            join: match v.at("lj").as_f64() {
                Some(2.0) => LineJoin::Round,
                Some(3.0) => LineJoin::Bevel,
                _ => LineJoin::Miter,
            },
            miter: v.at("ml").as_f32().unwrap_or(4.0),
            dash: v
                .at("d")
                .items()
                .iter()
                .filter_map(|d| {
                    let part = match d.at("n").as_str()? {
                        "d" => DashPart::Dash,
                        "g" => DashPart::Gap,
                        "o" => DashPart::Offset,
                        _ => return None,
                    };
                    Some((part, Prop::parse(d.at("v"), w)?))
                })
                .collect(),
            still_dash: None,
        };
        if line.dash.iter().all(|(_, p)| !matches!(p, Prop::Keys(_))) {
            line.still_dash = Some(line.dash_at(0.0).map(Arc::new));
        }
        line
    }

    fn at(&self, f: f32) -> Stroke {
        Stroke {
            width: opt(&self.w, f, 1.0),
            cap: self.cap,
            join: self.join,
            miter_limit: self.miter,
            dash: match &self.still_dash {
                Some(d) => d.clone(),
                None => self.dash_at(f).map(Arc::new),
            },
        }
    }

    /// The dash pattern at frame `f`.
    fn dash_at(&self, f: f32) -> Option<Dash> {
        let mut lengths = [0.0; vector::MAX_DASHES];
        let (mut n, mut offset) = (0, 0.0);
        for (part, p) in &self.dash {
            match part {
                DashPart::Offset => offset = p.get(f, 0.0),
                _ if n < lengths.len() => {
                    lengths[n] = p.get(f, 0.0);
                    n += 1;
                }
                _ => {}
            }
        }
        if n == 0 { None } else { Dash::new(&lengths[..n], offset) }
    }
}

/// A gradient's properties.
#[derive(Clone, Debug)]
struct Grad {
    radial: bool,
    s: Option<Prop>,
    e: Option<Prop>,
    /// A radial gradient's highlight: how far toward the edge (-100 to 100) and at what angle the focal point is.
    h: Option<Prop>,
    a: Option<Prop>,
    /// How many color stops come first in `g`; alpha stops follow them.
    count: usize,
    g: Option<Prop>,
    /// The stops at full opacity, when they aren't animated.
    fixed: Option<Arc<[Stop]>>,
}

impl Grad {
    fn parse(v: &Value, w: &mut Warnings) -> Grad {
        let g = v.at("g");
        let mut grad = Grad {
            radial: v.at("t").as_f64() == Some(2.0),
            s: Prop::parse(v.at("s"), w),
            e: Prop::parse(v.at("e"), w),
            h: Prop::parse(v.at("h"), w),
            a: Prop::parse(v.at("a"), w),
            count: g.at("p").as_f64().unwrap_or(0.0).max(0.0) as usize,
            g: Prop::parse(g.at("k"), w),
            fixed: None,
        };
        if matches!(grad.g, Some(Prop::Static(_))) {
            grad.fixed = grad.make_stops(0.0, 1.0, &mut Work::default());
        }
        grad
    }

    /// The stops at frame `f`, their colors times `alpha`.
    fn stops(&self, f: f32, alpha: f32, w: &mut Work) -> Option<Arc<[Stop]>> {
        match &self.fixed {
            Some(s) if alpha == 1.0 => Some(Arc::clone(s)),
            _ => self.make_stops(f, alpha, w),
        }
    }

    fn make_stops(&self, f: f32, alpha: f32, w: &mut Work) -> Option<Arc<[Stop]>> {
        let g = self.g.as_ref()?;
        let n = match g {
            Prop::Static(v) => v.len(),
            Prop::Keys(k) => k.first().map_or(0, |k| k.s.len()),
        };
        let v = &mut w.values;
        v.clear();
        v.resize(n, 0.0);
        g.value(f, v);
        let colors = self.count.min(v.len() / 4);
        if colors == 0 {
            return None;
        }
        let (cs, alphas) = v.split_at(colors * 4);
        let color_at = |t: f32| -> [f32; 3] {
            let c = cs.as_chunks::<4>().0;
            let i = c.partition_point(|s| s[0] < t);
            if i == 0 {
                return [c[0][1], c[0][2], c[0][3]];
            }
            if i >= c.len() {
                let l = c[c.len() - 1];
                return [l[1], l[2], l[3]];
            }
            let (a, b) = (c[i - 1], c[i]);
            let k = if b[0] > a[0] { (t - a[0]) / (b[0] - a[0]) } else { 1.0 };
            [1, 2, 3].map(|j| a[j] + (b[j] - a[j]) * k)
        };
        let alpha_pairs = alphas.as_chunks::<2>().0;
        let alpha_at = |t: f32| -> f32 {
            let i = alpha_pairs.partition_point(|s| s[0] < t);
            match (i, alpha_pairs.len()) {
                (_, 0) => 1.0,
                (0, _) => alpha_pairs[0][1],
                (i, n) if i >= n => alpha_pairs[n - 1][1],
                (i, _) => {
                    let (a, b) = (alpha_pairs[i - 1], alpha_pairs[i]);
                    let k = if b[0] > a[0] { (t - a[0]) / (b[0] - a[0]) } else { 1.0 };
                    a[1] + (b[1] - a[1]) * k
                }
            }
        };
        // Every color and alpha stop's offset, in order.
        let offsets = &mut w.offsets;
        offsets.clear();
        offsets.extend(cs.as_chunks::<4>().0.iter().map(|s| s[0]));
        offsets.extend(alpha_pairs.iter().map(|s| s[0]));
        offsets.sort_by(f32::total_cmp);
        offsets.dedup();
        let stops: Arc<[Stop]> = offsets
            .iter()
            .map(|&t| {
                let [r, g, b] = color_at(t);
                Stop {
                    offset: t.clamp(0.0, 1.0),
                    color: Color::rgba(r, g, b, alpha_at(t) * alpha),
                }
            })
            .collect();
        (!stops.iter().all(|s| s.color.is_transparent())).then_some(stops)
    }

    /// The brush at frame `f`, its colors times `alpha`, in coordinates `to_cmd` maps to the command's.
    fn brush(&self, f: f32, to_cmd: &Transform, alpha: f32, w: &mut Work) -> Option<Brush> {
        let stops = self.stops(f, alpha, w)?;
        let s = opt2(&self.s, f, [0.0; 2]);
        let e = opt2(&self.e, f, [0.0; 2]);
        let gradient = if self.radial {
            let r = (e[0] - s[0]).hypot(e[1] - s[1]);
            let h = (opt(&self.h, f, 0.0) / 100.0).clamp(-0.99, 0.99);
            let angle = (e[1] - s[1]).atan2(e[0] - s[0]) + opt(&self.a, f, 0.0).to_radians();
            let focal = [s[0] + angle.cos() * h * r, s[1] + angle.sin() * h * r];
            PathGradient::radial(s, r, focal, to_cmd, Spread::Pad, Arc::clone(&stops))
        } else {
            PathGradient::linear(s, e, to_cmd, Spread::Pad, Arc::clone(&stops))
        };
        Some(match gradient {
            Some(g) => Brush::gradient(g, to_cmd),
            None => Brush::Solid(stops[stops.len() - 1].color),
        })
    }
}

/// A shape layer's content.
#[derive(Clone, Debug)]
enum Item {
    Group {
        items: Vec<Item>,
        tr: Option<Xform>,
    },
    Geo {
        geo: Geo,
        reversed: bool,
        /// The path, made once, when nothing about it is animated.
        fixed: Option<Arc<Path>>,
    },
    Fill {
        c: Option<Prop>,
        o: Option<Prop>,
        rule: FillRule,
    },
    Stroke {
        c: Option<Prop>,
        o: Option<Prop>,
        line: Line,
    },
    GradFill {
        o: Option<Prop>,
        rule: FillRule,
        g: Grad,
    },
    GradStroke {
        o: Option<Prop>,
        line: Line,
        g: Grad,
    },
    Trim {
        s: Option<Prop>,
        e: Option<Prop>,
        o: Option<Prop>,
        /// Whether the shapes are trimmed as one path, one after another, instead of each on its own.
        together: bool,
    },
}

fn items(v: &Value, w: &mut Warnings) -> Vec<Item> {
    v.items().iter().filter_map(|i| item(i, w)).collect()
}

fn item(v: &Value, w: &mut Warnings) -> Option<Item> {
    if v.at("hd").as_bool() == Some(true) {
        return None;
    }
    let p = |k: &str, w: &mut Warnings| Prop::parse(v.at(k), w);
    let rule = if v.at("r").as_f64() == Some(2.0) {
        FillRule::EvenOdd
    } else {
        FillRule::NonZero
    };
    let reversed = v.at("d").as_f64() == Some(3.0);
    let geo = |geo: Geo| {
        let fixed = geo.is_static().then(|| {
            let mut b = PathBuilder::new();
            geo.build(0.0, reversed, &mut b);
            Arc::new(b.finish())
        });
        Some(Item::Geo { geo, reversed, fixed })
    };
    match v.at("ty").as_str()? {
        "gr" => {
            let mut tr = None;
            let mut list = Vec::new();
            for i in v.at("it").items() {
                if i.at("ty").as_str() == Some("tr") {
                    tr = Some(Xform::parse(i, w));
                } else if let Some(it) = item(i, w) {
                    list.push(it);
                }
            }
            Some(Item::Group { items: list, tr })
        }
        "sh" => geo(Geo::Path(ShapeProp::parse(v.at("ks"))?)),
        "rc" => geo(Geo::Rect {
            p: p("p", w),
            s: p("s", w),
            r: p("r", w),
        }),
        "el" => geo(Geo::Ellipse {
            p: p("p", w),
            s: p("s", w),
        }),
        "sr" => {
            let round = |k: &str| v.get(k).is_some_and(|r| nums(r.at("k")).iter().any(|n| *n != 0.0));
            if round("is") || round("os") {
                w.add("rounded star points are drawn sharp");
            }
            geo(Geo::Star {
                star: v.at("sy").as_f64() != Some(2.0),
                points: p("pt", w),
                p: p("p", w),
                r: p("r", w),
                ir: p("ir", w),
                or: p("or", w),
            })
        }
        "fl" => Some(Item::Fill {
            c: p("c", w),
            o: p("o", w),
            rule,
        }),
        "st" => Some(Item::Stroke {
            c: p("c", w),
            o: p("o", w),
            line: Line::parse(v, w),
        }),
        "gf" => Some(Item::GradFill {
            o: p("o", w),
            rule,
            g: Grad::parse(v, w),
        }),
        "gs" => Some(Item::GradStroke {
            o: p("o", w),
            line: Line::parse(v, w),
            g: Grad::parse(v, w),
        }),
        "tm" => Some(Item::Trim {
            s: p("s", w),
            e: p("e", w),
            o: p("o", w),
            together: v.at("m").as_f64() == Some(2.0),
        }),
        "rd" => {
            w.add("round corners aren't drawn");
            None
        }
        "mm" => {
            w.add("merge paths aren't drawn");
            None
        }
        "rp" => {
            w.add("repeaters aren't drawn");
            None
        }
        "op" | "pb" | "tw" | "zz" => {
            w.add("offset, pucker, twist and zig-zag aren't drawn");
            None
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Drawing a shape layer.

/// A shape's path in its group's coordinates, and the transform from them to the layer's.
#[derive(Clone, Debug)]
struct Geom {
    path: Arc<Path>,
    xform: Transform,
}

/// A fill or stroke: the shapes before it in its group (and in groups before it), its group's transform and the
/// opacity of the groups it's in.
#[derive(Clone, Debug)]
struct Paint<'a> {
    item: &'a Item,
    geoms: std::ops::Range<usize>,
    xform: Transform,
    opacity: f32,
}

fn draw_shapes(items: &[Item], f: f32, world: &Transform, opacity: f32, out: &mut Vec<Cmd>, sc: &mut Scratch) {
    let mut paints = reuse(std::mem::take(&mut sc.paints));
    collect(
        items,
        f,
        world,
        IDENTITY,
        opacity,
        &mut sc.geoms,
        &mut paints,
        &mut sc.work,
    );
    // The first item is on top.
    for p in paints.iter().rev() {
        paint(p, &sc.geoms, f, world, out, &mut sc.work);
    }
    sc.paints = reuse(paints);
    for g in sc.geoms.drain(..) {
        recycle(&mut sc.work.paths, g.path);
    }
}

/// Gathers a group's shapes and paints in order. Geometry is final before anything is painted, since a trim
/// changes the shapes before it whether they're painted before or after it.
#[allow(clippy::too_many_arguments)]
fn collect<'a>(
    items: &'a [Item],
    f: f32,
    world: &Transform,
    xform: Transform,
    opacity: f32,
    geoms: &mut Vec<Geom>,
    paints: &mut Vec<Paint<'a>>,
    w: &mut Work,
) {
    let start = geoms.len();
    for item in items {
        match item {
            Item::Group { items, tr } => {
                let (m, o) = match tr {
                    Some(t) => (t.matrix(f), t.o.get(f, 100.0) / 100.0),
                    None => (IDENTITY, 1.0),
                };
                if o > 0.0 {
                    collect(
                        items,
                        f,
                        world,
                        vector::concat(&xform, &m),
                        opacity * o,
                        geoms,
                        paints,
                        w,
                    );
                }
            }
            Item::Geo { geo, reversed, fixed } => geoms.push(Geom {
                path: match fixed {
                    Some(p) => Arc::clone(p),
                    None => new_path(&mut w.paths, |b| geo.build(f, *reversed, b)),
                },
                xform,
            }),
            Item::Trim { s, e, o, together } => trim(
                &mut geoms[start..],
                world,
                (opt(s, f, 0.0), opt(e, f, 100.0), opt(o, f, 0.0)),
                *together,
                w,
            ),
            _ => paints.push(Paint {
                item,
                geoms: start..geoms.len(),
                xform,
                opacity,
            }),
        }
    }
}

/// The color of a `c` property at `f`, times `alpha`.
fn color(c: &Option<Prop>, f: f32, alpha: f32) -> Color {
    let mut v = [0.0, 0.0, 0.0, 1.0];
    if let Some(c) = c {
        c.value(f, &mut v);
    }
    // Old files write 0 to 255.
    if v[..3].iter().any(|x| *x > 1.0) {
        for x in &mut v[..3] {
            *x /= 255.0;
        }
    }
    Color::rgba(v[0], v[1], v[2], (v[3] * alpha).clamp(0.0, 1.0))
}

fn paint(p: &Paint<'_>, geoms: &[Geom], f: f32, world: &Transform, out: &mut Vec<Cmd>, w: &mut Work) {
    let shapes = &geoms[p.geoms.clone()];
    if shapes.is_empty() {
        return;
    }
    // One path in the paint's coordinates: a shape's own when there's one in the same group.
    let path = if let [g] = shapes
        && g.xform == p.xform
    {
        Arc::clone(&g.path)
    } else {
        let Some(inv) = vector::invert(&p.xform) else { return };
        new_path(&mut w.paths, |b| {
            for g in shapes {
                append(b, &g.path, &vector::concat(&inv, &g.xform));
            }
        })
    };
    if path.is_empty() {
        return recycle(&mut w.paths, path);
    }
    let transform = vector::concat(world, &p.xform);
    let alpha = |o: &Option<Prop>| opt(o, f, 100.0) / 100.0 * p.opacity;
    let (style, brush) = match p.item {
        Item::Fill { c, o, rule } => (PathStyle::Fill(*rule), Brush::Solid(color(c, f, alpha(o)))),
        Item::Stroke { c, o, line } => (PathStyle::Stroke(line.at(f)), Brush::Solid(color(c, f, alpha(o)))),
        Item::GradFill { o, rule, g } => {
            let Some(b) = g.brush(f, &transform, alpha(o), w) else {
                return recycle(&mut w.paths, path);
            };
            (PathStyle::Fill(*rule), b)
        }
        Item::GradStroke { o, line, g } => {
            let Some(b) = g.brush(f, &transform, alpha(o), w) else {
                return recycle(&mut w.paths, path);
            };
            (PathStyle::Stroke(line.at(f)), b)
        }
        _ => return recycle(&mut w.paths, path),
    };
    if let Brush::Solid(c) = brush
        && c.is_transparent()
    {
        return recycle(&mut w.paths, path);
    }
    if let PathStyle::Stroke(s) = &style
        && (s.width.is_nan() || s.width <= 0.0)
    {
        return recycle(&mut w.paths, path);
    }
    out.push(Cmd::Path {
        path,
        transform,
        style,
        brush,
    });
}

/// `path`'s segments through `t`, onto `b`.
fn append(b: &mut PathBuilder, path: &Path, t: &Transform) {
    let a = |p: Point| vector::apply(t, p);
    for s in path.segs() {
        match *s {
            Seg::Move(p) => b.move_to(a(p)),
            Seg::Line(p) => b.line_to(a(p)),
            Seg::Quad(c, p) => b.quad_to(a(c), a(p)),
            Seg::Cubic(c1, c2, p) => b.cubic_to(a(c1), a(c2), a(p)),
            Seg::Close => b.close(),
        }
    }
}

/// Trims `geoms` to the part from `s` to `e` percent of the way along, moved on by `o` degrees of a full turn
/// (`seo`): each shape alike, or all of them as one path when `together`.
fn trim(geoms: &mut [Geom], world: &Transform, (s, e, o): (f32, f32, f32), together: bool, w: &mut Work) {
    let (mut a, mut b) = (s / 100.0, e / 100.0);
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    let shift = o / 360.0;
    let (a, b) = (a + shift, b + shift);
    if b - a >= 1.0 {
        return;
    }
    // The kept stretch, as one or two ranges within 0 to 1.
    let base = a.floor();
    let (a, b) = (a - base, b - base);
    let ranges = if b <= 1.0 {
        [(a, b), (0.0, 0.0)]
    } else {
        [(a, 1.0), (0.0, b - 1.0)]
    };
    let Work {
        lines,
        runs,
        lengths,
        paths,
        flats,
        next_flat,
        ..
    } = w;
    // Each shape flattened finely enough for how large it's drawn, or as it was before.
    lines.clear();
    runs.clear();
    lengths.clear();
    for g in geoms.iter() {
        let s = flat_scale(vector::max_scale(&vector::concat(world, &g.xform)));
        let key = g.path.key();
        let k = match flats.iter().position(|f| f.key == key && f.scale == s) {
            Some(k) => k,
            None => {
                let k = if flats.len() < FLATS {
                    flats.push(Flat::default());
                    flats.len() - 1
                } else {
                    let k = *next_flat;
                    *next_flat = (k + 1) % FLATS;
                    k
                };
                let f = &mut flats[k];
                f.lines.clear();
                vector::flatten(&g.path, &[s, 0.0, 0.0, s, 0.0, 0.0], &IDENTITY, &mut f.lines);
                (f.key, f.scale, f.length) = (key, s, polylines_length(&f.lines, 0..f.lines.len()));
                k
            }
        };
        let from = lines.len();
        lines.append(&flats[k].lines);
        runs.push(from..lines.len());
        lengths.push(flats[k].length);
    }
    let total: f32 = lengths.iter().sum();
    let mut before = 0.0;
    for (k, g) in geoms.iter_mut().enumerate() {
        let len = lengths[k];
        let cut_path = new_path(paths, |pb| {
            // Room for the whole shape, twice over (a cut can wrap around): a spare path grows to it once, not
            // frame by frame as a trim animates.
            let points: usize = runs[k].clone().map(|r| lines.get(r).0.len() + 2).sum();
            pb.reserve(2 * points);
            for &(ra, rb) in &ranges {
                if rb <= ra {
                    continue;
                }
                let (from, to) = if together {
                    (ra * total - before, rb * total - before)
                } else {
                    (ra * len, rb * len)
                };
                cut(lines, runs[k].clone(), from, to, pb);
            }
        });
        before += len;
        let old = std::mem::replace(&mut g.path, cut_path);
        recycle(paths, old);
    }
}

/// The scale a shape drawn `scale` times larger is flattened for trimming at: rounded up to one of 32 steps
/// per doubling, so that a shape turning or scaling a little is flattened alike (and still finely enough).
fn flat_scale(scale: f32) -> f32 {
    const LOW: u32 = (1 << 18) - 1;
    f32::from_bits((scale.max(1e-3).to_bits() + LOW) & !LOW)
}

/// The length of runs `range` of `lines`.
fn polylines_length(lines: &Polylines, range: std::ops::Range<usize>) -> f32 {
    range
        .map(|r| {
            let (l, closed) = lines.get(r);
            let n = l.len();
            let segs = if closed { n } else { n.saturating_sub(1) };
            (0..segs)
                .map(|i| {
                    let (p, q) = (l[i], l[(i + 1) % n]);
                    (q[0] - p[0]).hypot(q[1] - p[1])
                })
                .sum::<f32>()
        })
        .sum()
}

/// The stretch of runs `range` of `lines` from length `from` to `to`, as open polylines onto `b`.
fn cut(lines: &Polylines, range: std::ops::Range<usize>, from: f32, to: f32, b: &mut PathBuilder) {
    if to <= from {
        return;
    }
    let mut run = 0.0;
    for r in range {
        let (line, closed) = lines.get(r);
        let n = line.len();
        let segs = if closed { n } else { n.saturating_sub(1) };
        let mut down = false;
        for i in 0..segs {
            let (p, q) = (line[i], line[(i + 1) % n]);
            let l = (q[0] - p[0]).hypot(q[1] - p[1]);
            let (s0, s1) = (run, run + l);
            run = s1;
            if l <= 0.0 {
                continue;
            }
            if s1 > from && s0 < to {
                let t0 = (from - s0).max(0.0) / l;
                let t1 = (to - s0).min(l) / l;
                let at = |t: f32| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
                if !down {
                    b.move_to(at(t0));
                    down = true;
                }
                b.line_to(at(t1));
            } else {
                down = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-second, 10 fps animation of a 100 by 100 composition.
    fn anim(layers: &str) -> Animation {
        let text = format!(r##"{{"v":"5.7.0","fr":10,"ip":0,"op":10,"w":100,"h":100,"layers":[{layers}]}}"##);
        Animation::parse(&text).unwrap()
    }

    fn paths(a: &Animation, f: f32) -> Vec<Cmd> {
        let mut out = Vec::new();
        a.draw(f, &IDENTITY, &mut out);
        out
    }

    #[test]
    fn easing_follows_the_curve() {
        assert_eq!(ease((0.0, 0.0), (1.0, 1.0), 0.3), 0.3);
        // Ease in and out: slow at the ends, half way at the middle.
        let e = |p| ease((0.42, 0.0), (0.58, 1.0), p);
        assert!(e(0.1) < 0.05);
        assert!((e(0.5) - 0.5).abs() < 1e-4);
        assert!(e(0.9) > 0.95);
        // A curve that overshoots.
        assert!(ease((0.3, 0.0), (0.7, 1.5), 0.8) > 1.0);
    }

    #[test]
    fn keyframes_interpolate_and_hold() {
        let mut w = Warnings::default();
        let v = json::parse(
            r#"{"a":1,"k":[{"t":0,"s":[0,10],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},
                {"t":10,"s":[100,20],"h":1},{"t":20,"s":[50,50]}]}"#,
        )
        .unwrap();
        let p = Prop::parse(&v, &mut w).unwrap();
        assert_eq!(p.get2(-5.0, [0.0; 2]), [0.0, 10.0]);
        assert_eq!(p.get2(5.0, [0.0; 2]), [50.0, 15.0]);
        assert_eq!(p.get2(15.0, [0.0; 2]), [100.0, 20.0]);
        assert_eq!(p.get2(25.0, [0.0; 2]), [50.0, 50.0]);
        // Older files give each key's end value.
        let v = json::parse(r#"{"a":1,"k":[{"t":0,"s":[0],"e":[10]},{"t":10}]}"#).unwrap();
        let p = Prop::parse(&v, &mut w).unwrap();
        assert_eq!(p.get(5.0, 0.0), 5.0);
        assert_eq!(p.get(50.0, 0.0), 10.0);
        // A motion path bends through its tangents.
        let v = json::parse(r#"{"a":1,"k":[{"t":0,"s":[0,0],"to":[0,50],"ti":[0,50]},{"t":10,"s":[100,0]}]}"#).unwrap();
        let p = Prop::parse(&v, &mut w).unwrap();
        let [x, y] = p.get2(5.0, [0.0; 2]);
        assert!((x - 50.0).abs() < 0.5 && y > 30.0, "{x} {y}");
    }

    #[test]
    fn layers_draw_their_shapes_in_order() {
        let a = anim(
            r##"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,"ks":{"p":{"a":0,"k":[50,50]},"a":{"a":0,"k":[0,0]}},
                "shapes":[{"ty":"gr","it":[
                    {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[20,10]},"r":{"a":0,"k":0}},
                    {"ty":"st","c":{"a":0,"k":[0,0,1,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":2},"lc":2,"lj":1},
                    {"ty":"fl","c":{"a":0,"k":[1,0,0,1]},"o":{"a":0,"k":50},"r":1},
                    {"ty":"tr","p":{"a":0,"k":[0,0]},"a":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},
                     "r":{"a":0,"k":90},"o":{"a":0,"k":100}}]}]},
               {"ty":1,"ind":2,"ip":0,"op":5,"st":0,"ks":{},"sc":"#00ff00","sw":100,"sh":100}"##,
        );
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
        let cmds = paths(&a, 0.0);
        // The solid is the bottom layer; then the fill, under the stroke that comes before it.
        assert_eq!(cmds.len(), 3);
        let Cmd::Path { brush, .. } = &cmds[0] else { panic!() };
        assert_eq!(*brush, Brush::Solid(Color::rgba(0.0, 1.0, 0.0, 1.0)));
        let Cmd::Path {
            brush,
            transform,
            style,
            ..
        } = &cmds[1]
        else {
            panic!()
        };
        assert_eq!(*brush, Brush::Solid(Color::rgba(1.0, 0.0, 0.0, 0.5)));
        assert!(matches!(style, PathStyle::Fill(FillRule::NonZero)));
        // Turned a quarter, about the layer's position.
        let [x, y] = vector::apply(transform, [10.0, 0.0]);
        assert!((x - 50.0).abs() < 1e-4 && (y - 60.0).abs() < 1e-4, "{x} {y}");
        let Cmd::Path { style, .. } = &cmds[2] else { panic!() };
        assert!(matches!(style, PathStyle::Stroke(s) if s.width == 2.0 && s.cap == LineCap::Round));
        // Past the solid's out point, only the shapes.
        assert_eq!(paths(&a, 6.0).len(), 2);
    }

    #[test]
    fn masks_clip_their_layers() {
        let square = r#"{"a":0,"k":{"c":true,"v":[[10,10],[30,10],[30,30],[10,30]],
            "i":[[0,0],[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0],[0,0]]}}"#;
        let solid = |masks: &str| {
            format!(
                r##"{{"ty":1,"ind":1,"ip":0,"op":10,"st":0,"ks":{{}},"sc":"#ff0000","sw":100,"sh":100,
                "hasMask":true,"masksProperties":[{masks}]}}"##
            )
        };
        // One that adds: the square, and nothing else.
        let a = anim(&solid(&format!(
            r#"{{"mode":"a","pt":{square},"o":{{"a":0,"k":100}}}}"#
        )));
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
        let cmds = paths(&a, 0.0);
        assert_eq!(cmds.len(), 3);
        let Cmd::PushClipPath(c) = &cmds[0] else {
            panic!("{:?}", cmds[0])
        };
        assert_eq!(c.parts.len(), 1);
        assert!(c.parts[0].is_plain());
        assert!(matches!(cmds[1], Cmd::Path { .. }) && cmds[2] == Cmd::PopClip);
        // One that subtracts, at half opacity, starts from the whole frame.
        let a = anim(&solid(&format!(r#"{{"mode":"s","pt":{square},"o":{{"a":0,"k":50}}}}"#)));
        let Cmd::PushClipPath(c) = &paths(&a, 0.0)[0] else {
            panic!()
        };
        assert_eq!(c.parts.len(), 2);
        assert!(c.parts[0].is_plain(), "the frame");
        assert_eq!((c.parts[1].op, c.parts[1].alpha), (ClipOp::Subtract, 0.5));
        // An inverted one that adds marks the frame, at no coverage, for how far it reaches.
        let a = anim(&solid(&format!(r#"{{"mode":"a","inv":true,"pt":{square}}}"#)));
        let Cmd::PushClipPath(c) = &paths(&a, 0.0)[0] else {
            panic!()
        };
        assert_eq!(c.parts.len(), 2);
        assert_eq!(c.parts[0].alpha, 0.0);
        assert!(c.parts[1].inverted);
        // Its coverage: inside the frame but outside the square.
        let m = crate::cpu::clip_mask(c, [0, 0]);
        let at = |x: i32, y: i32| m.cov[((y - m.y) as usize) * m.w + (x - m.x) as usize];
        assert_eq!((at(20, 20), at(5, 5), at(50, 50)), (0.0, 1.0, 1.0));
        // Masks whose mode is none don't clip.
        let a = anim(&solid(&format!(r#"{{"mode":"n","pt":{square}}}"#)));
        assert_eq!(paths(&a, 0.0).len(), 1);
    }

    #[test]
    fn track_mattes_mask_the_layer_below() {
        let a = anim(
            r##"{"ty":1,"ind":1,"td":1,"ip":0,"op":10,"st":0,"ks":{},"sc":"#ffffff","sw":50,"sh":50},
               {"ty":1,"ind":2,"tt":3,"ip":0,"op":10,"st":0,"ks":{},"sc":"#ff0000","sw":100,"sh":100},
               {"ty":1,"ind":3,"ip":0,"op":10,"st":0,"ks":{},"sc":"#00ff00","sw":100,"sh":100,"tt":2,"tp":1}"##,
        );
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
        let cmds = paths(&a, 0.0);
        let kinds: Vec<&str> = cmds
            .iter()
            .map(|c| match c {
                Cmd::PushMask {
                    luminance: true,
                    inverted: false,
                } => "luma",
                Cmd::PushMask {
                    luminance: false,
                    inverted: true,
                } => "alpha inverted",
                Cmd::MaskContent => "content",
                Cmd::PopMask => "pop",
                Cmd::Path { .. } => "path",
                _ => "other",
            })
            .collect();
        // Bottom first: the green solid, inverted by the white one it names; then the red one, by the white one
        // above it, which isn't drawn on its own.
        assert_eq!(
            kinds,
            [
                "alpha inverted",
                "path",
                "content",
                "path",
                "pop",
                "luma",
                "path",
                "content",
                "path",
                "pop"
            ]
        );
    }

    #[test]
    fn parents_precomps_and_trims() {
        let text = r#"{"fr":10,"ip":0,"op":20,"w":100,"h":100,
            "assets":[{"id":"inner","layers":[
                {"ty":4,"ind":1,"ip":0,"op":100,"st":0,"ks":{},
                 "shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[10,10]}},
                           {"ty":"st","c":{"a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":1}},
                           {"ty":"tm","s":{"a":0,"k":0},"e":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[100]}]},
                            "o":{"a":0,"k":0},"m":1}]}]}],
            "layers":[
                {"ty":3,"ind":1,"ip":0,"op":20,"st":0,"ks":{"p":{"a":0,"k":[30,40]}}},
                {"ty":0,"ind":2,"parent":1,"refId":"inner","ip":0,"op":20,"st":5,"ks":{"p":{"a":0,"k":[5,0]}},
                 "w":100,"h":100},
                {"ty":4,"ind":3,"ip":0,"op":20,"st":0,"ks":{},"hasMask":true,"shapes":[]}]}"#;
        let a = Animation::parse(text).unwrap();
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
        // The precomp starts at frame 5, so its trim is empty before then.
        assert!(paths(&a, 4.0).is_empty());
        let cmds = paths(&a, 10.0);
        assert_eq!(cmds.len(), 1);
        let Cmd::Path { path, transform, .. } = &cmds[0] else {
            panic!()
        };
        // Its parent moves it, then its own position.
        assert_eq!([transform[4], transform[5]], [35.0, 40.0]);
        // Half the circle's length: from the top, clockwise round to the bottom.
        let mut lines = Polylines::default();
        vector::flatten(path, &IDENTITY, &IDENTITY, &mut lines);
        let len = polylines_length(&lines, 0..lines.len());
        assert!((len - std::f32::consts::PI * 5.0).abs() < 0.2, "{len}");
        let last = *lines.get(lines.len() - 1).0.last().unwrap();
        assert!(last[0].abs() < 0.01 && (last[1] - 5.0).abs() < 0.01, "{last:?}");
        assert!(paths(&a, 19.0).len() == 1);
    }

    /// Trims of shapes flattened before, by this animation or another, cut the same paths as fresh ones: a
    /// spinning, trimmed arc drawn twice over with one scratch, frame by frame, against each frame drawn alone.
    #[test]
    fn trims_of_shapes_flattened_before_are_fresh() {
        let a = anim(
            r#"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,
                "ks":{"p":{"a":0,"k":[50,50]},"r":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[360]}]}},
                "shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[40,40]}},
                          {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":1,"k":[{"t":0,"s":[10,10]},{"t":10,"s":[30,20]}]},
                           "r":{"a":0,"k":2}},
                          {"ty":"st","c":{"a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":3}},
                          {"ty":"tm","s":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[60]}]},"e":{"a":0,"k":75},
                           "o":{"a":0,"k":0},"m":1}]}"#,
        );
        let mut scratch = Scratch::default();
        let mut trimmed = 0;
        for pass in 0..2 {
            for i in 0..40 {
                let f = i as f32 / 4.0;
                let s = 1.0 + pass as f32 * 3.0;
                let to_page = [s, 0.0, 0.0, s, 10.0 * pass as f32, 0.0];
                let mut again = Vec::new();
                a.draw_with(f, &to_page, &mut again, &mut scratch);
                let mut fresh = Vec::new();
                a.draw_with(f, &to_page, &mut fresh, &mut Scratch::default());
                assert_eq!(again, fresh, "pass {pass}, frame {f}");
                trimmed += fresh.iter().filter(|c| matches!(c, Cmd::Path { .. })).count();
            }
        }
        assert!(trimmed >= 80, "{trimmed}");
    }

    /// A frame that draws a path just as the last frame did keeps the last frame's path, so the lists holding
    /// them compare it by identity; it still draws what the frame drawn alone does. A spinning arc whose trim
    /// holds still: only its transform changes from frame to frame.
    #[test]
    fn unchanged_paths_are_last_frames() {
        let a = anim(
            r#"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,
                "ks":{"p":{"a":0,"k":[50,50]},"r":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[360]}]}},
                "shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[40,40]}},
                          {"ty":"st","c":{"a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":3}},
                          {"ty":"tm","s":{"a":1,"k":[{"t":0,"s":[0]},{"t":4,"s":[30]},{"t":10,"s":[30]}]},
                           "e":{"a":0,"k":75},"o":{"a":0,"k":0},"m":1}]}"#,
        );
        let path_of = |cmds: &[Cmd]| {
            cmds.iter()
                .find_map(|c| match c {
                    Cmd::Path { path, .. } => Some(Arc::clone(path)),
                    _ => None,
                })
                .expect("a path")
        };
        let mut scratch = Scratch::default();
        let mut last: Option<(Vec<Cmd>, f32)> = None;
        let mut kept = 0;
        for i in 0..10 {
            let f = i as f32;
            let to_page = [1.0, 0.0, 0.0, 1.0, 5.0, 0.0];
            let mut again = Vec::new();
            a.draw_with(f, &to_page, &mut again, &mut scratch);
            let mut fresh = Vec::new();
            a.draw_with(f, &to_page, &mut fresh, &mut Scratch::default());
            assert_eq!(again, fresh, "frame {f}");
            if let Some((was, wf)) = &last {
                let (p, q) = (path_of(&again), path_of(was));
                // From frame 4 on, the trim holds: the same path, drawn again.
                assert_eq!(Arc::ptr_eq(&p, &q), *wf >= 4.0, "frame {f}");
                kept += usize::from(Arc::ptr_eq(&p, &q));
            }
            last = Some((again, f));
        }
        assert_eq!(kept, 5);
    }

    /// Copies of an animation, drawn at the same frame and size with one scratch, draw what each draws alone,
    /// moved into place: masks, gradients and trims, at frames and sizes that come round again.
    #[test]
    fn copies_draw_as_alone() {
        let a = anim(
            r#"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,"hasMask":true,
                "masksProperties":[{"mode":"s","inv":false,"o":{"a":0,"k":100},
                  "pt":{"a":0,"k":{"c":true,"i":[[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0]],"v":[[0,0],[60,0],[0,60]]}}}],
                "ks":{"p":{"a":0,"k":[50,50]},"r":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[360]}]}},
                "shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[40,40]}},
                          {"ty":"gf","o":{"a":0,"k":100},"r":1,"t":1,"s":{"a":0,"k":[-20,0]},"e":{"a":0,"k":[20,0]},
                           "g":{"p":2,"k":{"a":0,"k":[0,1,0,0, 1,0,0,1]}}},
                          {"ty":"st","c":{"a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":3}},
                          {"ty":"tm","s":{"a":1,"k":[{"t":0,"s":[0]},{"t":10,"s":[60]}]},"e":{"a":0,"k":75},
                           "o":{"a":0,"k":0},"m":1}]}"#,
        );
        let b = Animation::parse(&format!(
            r##"{{"v":"5.7.0","fr":10,"ip":0,"op":10,"w":100,"h":100,"layers":[{}]}}"##,
            r#"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,"ks":{},
                "shapes":[{"ty":"rc","p":{"a":0,"k":[50,50]},"s":{"a":0,"k":[30,30]},"r":{"a":0,"k":0}},
                          {"ty":"fl","c":{"a":0,"k":[1,0,0,1]},"o":{"a":0,"k":100}}]}"#
        ))
        .unwrap();
        let mut scratch = Scratch::default();
        let mut drew = 0;
        for f in [0.0, 2.5, 2.5, 7.0, 0.0] {
            for copy in 0..6 {
                let s = if copy % 3 == 2 { 0.5 } else { 1.5 };
                let to_page = [s, 0.0, 0.0, s, 37.25 * copy as f32, -11.5 * copy as f32];
                for anim in [&a, &b] {
                    let mut shared = Vec::new();
                    anim.draw_with(f, &to_page, &mut shared, &mut scratch);
                    let mut alone = Vec::new();
                    anim.draw_with(f, &to_page, &mut alone, &mut Scratch::default());
                    assert_eq!(shared, alone, "frame {f}, copy {copy}");
                    drew += alone.len();
                }
            }
        }
        assert!(drew > 100, "{drew}");
        // The gradient moves with its shape: it's where it is when drawn at the origin, then moved.
        let mut at = |x: f32| {
            let mut out = Vec::new();
            a.draw_with(1.0, &[1.0, 0.0, 0.0, 1.0, x, 0.0], &mut out, &mut scratch);
            out.into_iter()
                .find_map(|c| match c {
                    Cmd::Path {
                        brush: Brush::Gradient(g),
                        transform,
                        ..
                    } => Some((g.to_unit_through(&transform).unwrap(), transform)),
                    _ => None,
                })
                .unwrap()
        };
        let ((u0, t0), (u1, t1)) = (at(0.0), at(25.0));
        let p = [3.0, 4.0];
        let (q0, q1) = (vector::apply(&t0, p), vector::apply(&t1, p));
        assert!((q1[0] - q0[0] - 25.0).abs() < 1e-4);
        let (g0, g1) = (vector::apply(&u0, q0), vector::apply(&u1, q1));
        assert!(
            (g0[0] - g1[0]).abs() < 1e-5 && (g0[1] - g1[1]).abs() < 1e-5,
            "{g0:?} {g1:?}"
        );
    }

    #[test]
    fn gradients_take_color_and_alpha_stops() {
        let a = anim(
            r#"{"ty":4,"ind":1,"ip":0,"op":10,"st":0,"ks":{},"shapes":[
                {"ty":"rc","p":{"a":0,"k":[50,50]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0}},
                {"ty":"gf","o":{"a":0,"k":100},"r":1,"t":1,"s":{"a":0,"k":[0,0]},"e":{"a":0,"k":[100,0]},
                 "g":{"p":2,"k":{"a":0,"k":[0,1,0,0, 1,0,0,1, 0,1, 0.5,0]}}}]}"#,
        );
        let cmds = paths(&a, 0.0);
        let Cmd::Path {
            brush: Brush::Gradient(g),
            ..
        } = &cmds[0]
        else {
            panic!("{cmds:?}")
        };
        assert_eq!(g.stops.len(), 3);
        assert_eq!(g.stops[1].offset, 0.5);
        assert_eq!(g.stops[1].color.a, 0.0);
        assert_eq!(g.stops[2].color.a, 0.0);
        assert!((g.t([25.0, 7.0]) - 0.25).abs() < 1e-5);
    }

    #[test]
    fn frames_loop_or_hold() {
        let a = anim("");
        assert_eq!(a.duration(), 1.0);
        assert!((a.frame_at(0.25, true) - 2.5).abs() < 1e-5);
        assert!((a.frame_at(1.25, true) - 2.5).abs() < 1e-4);
        assert!(a.frame_at(3.0, false) < 10.0 && a.frame_at(3.0, false) > 9.99);
        assert!(Animation::parse("{}").is_err());
        assert!(Animation::parse("[").is_err());
    }
}
