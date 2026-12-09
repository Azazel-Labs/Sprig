//! Drawing a frame: the scratch a frame reuses, moved commands, masks and each layer's world transform.

use super::*;

/// Working memory for drawing frames, kept between them: see [`Animation::draw_with`]. Paths drawn earlier that
/// nothing holds any more ([`Scratch::recycle`]) are filled again for the next frame's.
#[derive(Clone, Debug, Default)]
pub struct Scratch {
    /// The composition's corners on the page: what a mask that starts full, or is inverted, reaches to.
    pub(crate) frame: [Point; 4],
    pub(crate) worlds: Vec<Option<Transform>>,
    pub(crate) geoms: Vec<Geom>,
    /// Always empty between frames: its memory is reused for each frame's paints, which borrow the animation.
    pub(crate) paints: Vec<Paint<'static>>,
    pub(crate) work: Work,
    /// The last frame drawn of each of the last few animations, the oldest replaced first.
    pub(crate) drawn: Vec<Drawn>,
    pub(crate) next_drawn: usize,
    /// An emptied frame's command list, to draw the next new frame into.
    pub(crate) spare_cmds: Vec<Cmd>,
}

/// A frame of an animation drawn without being moved into place: the animation's id, the frame, its size and
/// the transform it was drawn through (as bits), and what it drew.
#[derive(Clone, Debug, Default)]
pub(crate) struct Drawn {
    pub(crate) id: u64,
    pub(crate) key: [u32; 7],
    pub(crate) cmds: Vec<Cmd>,
}

/// How many animations a [`Scratch`] keeps a frame of.
pub(crate) const DRAWN: usize = 8;

/// `c` moved by `by` on the page.
pub(crate) fn moved(c: &Cmd, [x, y]: [f32; 2]) -> Cmd {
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
pub(crate) fn place(to: &mut Cmd, c: &Cmd, [x, y]: [f32; 2], work: &mut Work) -> bool {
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
pub(crate) struct Work {
    /// Shapes flattened for trimming: each shape's runs, and its length.
    pub(crate) lines: Polylines,
    pub(crate) runs: Vec<std::ops::Range<usize>>,
    pub(crate) lengths: Vec<f32>,
    /// A gradient's values at a frame, and its stops' offsets.
    pub(crate) values: Vec<f32>,
    pub(crate) offsets: Vec<f32>,
    pub(crate) paths: Vec<Arc<Path>>,
    /// Spare mask lists, with the paths they held, to fill again with as many masks.
    pub(crate) clips: Vec<Arc<[ClipPart]>>,
    /// Shapes flattened for trimming in earlier trims, the oldest replaced first: a trim animates over shapes
    /// that mostly don't change, and copies of an animation draw the same ones.
    pub(crate) flats: Vec<Flat>,
    pub(crate) next_flat: usize,
}

/// A shape flattened for trimming: its path's key, the scale it was flattened for, the runs and their length.
#[derive(Clone, Debug, Default)]
pub(crate) struct Flat {
    pub(crate) key: u64,
    pub(crate) scale: f32,
    pub(crate) lines: Polylines,
    pub(crate) length: f32,
}

/// How many flattened shapes a [`Work`] keeps.
pub(crate) const FLATS: usize = 32;

/// How many spare paths a [`Scratch`] keeps.
pub(crate) const SPARE_PATHS: usize = 4096;

/// How many spare mask lists a [`Scratch`] keeps.
pub(crate) const SPARE_CLIPS: usize = 256;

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

pub(crate) fn recycle_cmd(work: &mut Work, c: Cmd) {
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
pub(crate) fn rebuild(path: &mut Arc<Path>, paths: &mut Vec<Arc<Path>>, build: impl FnOnce(&mut PathBuilder)) {
    match Arc::get_mut(path) {
        Some(p) => {
            let mut b = PathBuilder::reuse(p);
            build(&mut b);
            b.finish_into(p);
        }
        None => *path = new_path(paths, build),
    }
}

pub(crate) fn recycle(paths: &mut Vec<Arc<Path>>, mut path: Arc<Path>) {
    if paths.len() < SPARE_PATHS && Arc::get_mut(&mut path).is_some() {
        paths.push(path);
    }
}

/// A path drawn by `build`, in a spare path's memory when there is one.
pub(crate) fn new_path(paths: &mut Vec<Arc<Path>>, build: impl FnOnce(&mut PathBuilder)) -> Arc<Path> {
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
pub(crate) fn reuse<'a, 'b>(mut v: Vec<Paint<'a>>) -> Vec<Paint<'b>> {
    v.clear();
    // Collecting from a vector's own iterator into a vector of the same layout reuses its memory.
    v.into_iter().map(|_| unreachable!("the vector is empty")).collect()
}

/// Opens the clip a layer's masks make at its frame `f`, with `world` its transform to the page. Masks combine in
/// order, from nothing when the first adds and from everything (the composition's frame) otherwise.
pub(crate) fn push_masks(masks: &[Mask], f: f32, world: &Transform, out: &mut Vec<Cmd>, sc: &mut Scratch) -> bool {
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
pub(crate) fn world(layers: &[Layer], i: usize, f: f32, worlds: &mut [Option<Transform>], depth: u32) -> Transform {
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
