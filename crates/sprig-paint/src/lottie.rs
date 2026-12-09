//! Lottie (Bodymovin) animations: a file is parsed once into a model, then drawn at any frame as [`Cmd::Path`]s,
//! so an animation is vector drawing like an svg's, with the same masks, gradients and caches.
//!
//! Drawn: shape layers (groups, paths, rectangles, ellipses, stars and polygons; fills, strokes with dashes,
//! linear and radial gradient fills and strokes; trim paths), solid layers, null layers, precompositions with time
//! remapping, parenting, layer masks (every mode, inverted, with opacity), track mattes (alpha and luma, inverted
//! or not), and every transform property, with Bézier easing, holds and curved motion paths. What a file uses
//! beyond that is listed in [`Animation::warnings`] and left out: mask expansion and feathering, effects, images,
//! text, expressions, and some shape modifiers.
mod frame;
mod keys;
mod model;
mod shapes;

pub use frame::*;
use keys::*;
use model::*;
use shapes::*;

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

#[cfg(test)]
mod tests;
