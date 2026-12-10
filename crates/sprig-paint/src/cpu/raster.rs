//! The rasterizer: transforms, clips, regions and drawing each command into pixels.

use super::*;

/// A transform as the rasterizers apply it: from local coordinates to device pixels and back, and how much it
/// scales distances (the square root of its determinant's size; 0 when it flattens everything).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xf {
    pub fwd: Transform,
    pub inv: Transform,
    pub scale: f32,
}

impl Xf {
    pub const IDENTITY: Xf = Xf {
        fwd: vector::IDENTITY,
        inv: vector::IDENTITY,
        scale: 1.0,
    };

    pub fn new(fwd: Transform) -> Xf {
        match vector::invert(&fwd) {
            Some(inv) => Xf {
                fwd,
                inv,
                scale: (fwd[0] * fwd[3] - fwd[1] * fwd[2]).abs().sqrt(),
            },
            None => Xf {
                fwd,
                inv: [0.0; 6],
                scale: 0.0,
            },
        }
    }

    /// Whether it only moves things: coverage is then exact, as without one.
    #[inline]
    pub fn moves_only(&self) -> bool {
        vector::is_translation(&self.fwd)
    }

    /// Whether it moves by whole pixels only: masks then land on pixels exactly.
    #[inline]
    pub fn whole_pixels(&self) -> bool {
        self.moves_only() && self.fwd[4].fract() == 0.0 && self.fwd[5].fract() == 0.0
    }

    /// The device pixels the local rectangle `x0, y0, x1, y1` may touch: x0, y0, x1, y1. A transform that turns or
    /// stretches grows them by a pixel, for the edges' antialiasing and masks' filtering.
    #[inline]
    pub fn device_bounds(&self, r: [f32; 4]) -> [f32; 4] {
        if self.moves_only() {
            let [_, _, _, _, e, f] = self.fwd;
            return [r[0] + e, r[1] + f, r[2] + e, r[3] + f];
        }
        let b = vector::bounds(&self.fwd, r);
        [b[0] - 1.0, b[1] - 1.0, b[2] + 1.0, b[3] + 1.0]
    }
}

/// A clip as pushed: its shape in its transform's coordinates, and the device bounds of it and the clips around it.
#[derive(Clone, Debug)]
pub(crate) struct Clip {
    pub(crate) shape: ClipShape,
    pub(crate) xf: Xf,
    pub(crate) bounds: [f32; 4],
}

#[derive(Clone, Debug)]
pub(crate) enum ClipShape {
    Rect(RRect),
    /// A clip path's mask, its top-left texel at `at`, and its key in the path cache it goes back to.
    Mask {
        mask: GlyphMask,
        at: [f32; 2],
        key: vector::MaskKey,
    },
}

impl ClipShape {
    /// Whether it's a plain rectangle.
    pub(crate) fn is_rect(&self) -> bool {
        matches!(self, ClipShape::Rect(r) if r.is_rect())
    }
}

#[derive(Default)]
pub(crate) struct Raster {
    pub(crate) w: usize,
    pub(crate) h: usize,
    pub(crate) layers: Vec<Layer>,
    pub(crate) clips: Vec<Clip>,
    /// The transforms open, outermost first; the page's identity is always at the bottom.
    pub(crate) xfs: Vec<Xf>,
    pub(crate) glyphs: FastMap<(FontId, u32, u32, u8, u32, u32), GlyphMask>,
    pub(crate) paths: FastMap<vector::MaskKey, GlyphMask>,
    /// Glyphs' distance fields, by font, glyph and skew: big and scaled text is drawn from them.
    pub(crate) fields: FastMap<(FontId, u32, u32), GlyphField>,
    /// The pixels drawing may change: all of them, but for drawing part of a page again.
    pub(crate) limit: Region,
    /// The pixels what's drawn reaches, inside the page and the clips, whatever the limit: set as it's drawn.
    pub(crate) touched: std::cell::Cell<Option<Region>>,
    /// The pixels drawn inside the limit since the innermost filter opened, which its steps run over.
    pub(crate) drawn: std::cell::Cell<Option<Region>>,
    /// Layers' memory, to open more in.
    pub(crate) spare: Vec<Vec<[f32; 4]>>,
    /// What the alpha of what's drawn is multiplied by: the `PushOpacity`s open (a mask's source starts again
    /// from 1).
    pub(crate) alpha: f32,
    /// What it was outside each `PushOpacity` and mask source open, innermost last.
    pub(crate) alphas: Vec<f32>,
    /// The list's time, which effects are drawn at.
    pub(crate) time: f64,
    /// What an effect's frame is built in, kept for the next.
    pub(crate) fx: sprig_fx::Fx,
}

/// An integer pixel region: x0..x1, y0..y1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Region {
    pub(crate) x0: usize,
    pub(crate) y0: usize,
    pub(crate) x1: usize,
    pub(crate) y1: usize,
}

impl Region {
    pub(crate) const NONE: Region = Region {
        x0: 0,
        y0: 0,
        x1: 0,
        y1: 0,
    };

    pub(crate) fn all(w: usize, h: usize) -> Region {
        Region {
            x0: 0,
            y0: 0,
            x1: w,
            y1: h,
        }
    }

    pub(crate) fn union(a: Option<Region>, b: Option<Region>) -> Option<Region> {
        match (a, b) {
            (Some(a), Some(b)) => Some(Region {
                x0: a.x0.min(b.x0),
                y0: a.y0.min(b.y0),
                x1: a.x1.max(b.x1),
                y1: a.y1.max(b.y1),
            }),
            (a, None) => a,
            (None, b) => b,
        }
    }

    pub(crate) fn meets(self, o: Region) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }

    /// It grown by `by` pixels each way, inside a `w` by `h` page.
    pub(crate) fn grown(self, by: f32, w: usize, h: usize) -> Region {
        let by = by.max(0.0).ceil() as usize;
        Region {
            x0: self.x0.saturating_sub(by),
            y0: self.y0.saturating_sub(by),
            x1: (self.x1 + by).min(w),
            y1: (self.y1 + by).min(h),
        }
    }
}

impl Raster {
    /// Starts drawing a `w` by `h` page within `limit`, which starts as `canvas` there; what was drawn outside it
    /// is kept, when the page is the size it was.
    pub(crate) fn start(&mut self, w: usize, h: usize, canvas: Color, limit: Region) {
        self.drawn.set(None);
        while self.layers.len() > 1 {
            let top = self.layers.pop().expect("layer");
            self.keep(top);
        }
        if self.layers.is_empty() {
            self.layers.push(Layer {
                px: Vec::new(),
                opacity: 1.0,
                mask: LayerMask::None,
                filter: None,
            });
        }
        let c = premul(canvas);
        let base = &mut self.layers[0].px;
        if (self.w, self.h) != (w, h) || base.len() != w * h {
            base.clear();
            base.resize(w * h, c);
            self.spare.clear();
        } else {
            for y in limit.y0..limit.y1 {
                base[y * w + limit.x0..y * w + limit.x1].fill(c);
            }
        }
        (self.w, self.h, self.limit) = (w, h, limit);
        self.clips.clear();
        self.xfs.clear();
        self.xfs.push(Xf::IDENTITY);
        self.alpha = 1.0;
        self.alphas.clear();
    }

    /// Closes what's left open.
    pub(crate) fn finish(&mut self) {
        while self.layers.len() > 1 {
            self.pop_layer();
        }
        while let Some(clip) = self.clips.pop() {
            if let ClipShape::Mask { mask, key, .. } = clip.shape {
                self.paths.insert(key, mask);
            }
        }
    }

    /// Writes the drawing's pixels in `region` into `image`, which is the page's size, straight.
    pub(crate) fn store(&self, image: &mut Image, region: Region) {
        let px = &self.layers[0].px;
        for y in region.y0..region.y1 {
            let row = y * self.w;
            for x in region.x0..region.x1 {
                let p = px[row + x];
                let a = p[3].clamp(0.0, 1.0);
                let un = |c: f32| if a > 0.0 { (c / a).clamp(0.0, 1.0) } else { 0.0 };
                let i = (row + x) * 4;
                image.pixels[i..i + 4].copy_from_slice(&[to8(un(p[0])), to8(un(p[1])), to8(un(p[2])), to8(a)]);
            }
        }
    }

    /// A clear layer's pixels, clear within the limit (nothing draws outside it).
    pub(crate) fn new_layer(&mut self) -> Vec<[f32; 4]> {
        let (w, l) = (self.w, self.limit);
        match self.spare.pop() {
            Some(mut px) if px.len() == w * self.h => {
                for y in l.y0..l.y1 {
                    px[y * w + l.x0..y * w + l.x1].fill([0.0; 4]);
                }
                px
            }
            _ => vec![[0.0; 4]; w * self.h],
        }
    }

    /// Keeps a closed layer's memory for the next.
    pub(crate) fn keep(&mut self, layer: Layer) {
        self.spare.push(layer.px);
        if let LayerMask::Masked { px, .. } = layer.mask {
            self.spare.push(px);
        }
    }

    pub(crate) fn xf(&self) -> Xf {
        *self.xfs.last().expect("page transform")
    }

    /// Draws `cmd`, of a list whose glyphs are `glyphs`.
    pub(crate) fn cmd(&mut self, cmd: &Cmd, glyphs: &[GlyphPos], engine: &mut dyn GlyphSource) {
        if self.xf().scale <= 0.0 && !matches!(cmd, Cmd::PopTransform | Cmd::PushTransform(_)) {
            // A transform that flattens everything: nothing inside shows (clips and layers still pair up).
            match cmd {
                Cmd::PushClip(_)
                | Cmd::PushClipPath(_)
                | Cmd::PopClip
                | Cmd::PushLayer { .. }
                | Cmd::PopLayer
                | Cmd::PushOpacity { .. }
                | Cmd::PopOpacity
                | Cmd::PushMask { .. }
                | Cmd::MaskContent
                | Cmd::PopMask
                | Cmd::PushFilter(_)
                | Cmd::PopFilter => {}
                _ => return,
            }
        }
        match cmd {
            Cmd::Fill { shape, paint } => self.fill(shape, paint),
            Cmd::Border {
                outer,
                widths,
                colors,
                dash,
            } => self.border(outer, *widths, colors.map(Rgba8::color), *dash),
            Cmd::Shadow {
                shape,
                color,
                sigma,
                clip_out,
            } => self.shadow(shape, *color, *sigma, clip_out),
            Cmd::InsetShadow {
                shape,
                hole,
                color,
                sigma,
            } => self.inset_shadow(shape, hole, *color, *sigma),
            Cmd::Glyphs {
                font,
                size,
                color,
                skew,
                blur,
                origin,
                glyphs: run,
            } => self.glyph_run(
                engine,
                *font,
                *size,
                *color,
                [*skew, *blur],
                *origin,
                &glyphs[run.range()],
            ),
            Cmd::Path {
                path,
                transform,
                style,
                brush,
            } => self.path(path, transform, style, brush),
            Cmd::PushClip(c) => {
                let r = c.rect;
                self.push_clip(ClipShape::Rect(*c), [r.x, r.y, r.right(), r.bottom()]);
            }
            Cmd::PushClipPath(c) => {
                let (ox, oy, sub) = snap_path(&c.transform);
                let key = clip_key(c, sub);
                let mask = self.paths.remove(&key).unwrap_or_else(|| clip_mask(c, sub));
                let at = [ox + mask.x as f32, oy + mask.y as f32];
                let r = [at[0], at[1], at[0] + mask.w as f32, at[1] + mask.h as f32];
                self.push_clip(ClipShape::Mask { mask, at, key }, r);
            }
            Cmd::PopClip => {
                if let Some(Clip {
                    shape: ClipShape::Mask { mask, key, .. },
                    ..
                }) = self.clips.pop()
                {
                    self.paths.insert(key, mask);
                }
            }
            Cmd::PushLayer { opacity } => {
                let px = self.new_layer();
                self.layers.push(Layer {
                    px,
                    opacity: *opacity,
                    mask: LayerMask::None,
                    filter: None,
                });
            }
            Cmd::PushOpacity { opacity } => {
                self.alphas.push(self.alpha);
                self.alpha *= opacity;
            }
            Cmd::PopOpacity => {
                self.alpha = self.alphas.pop().unwrap_or(1.0);
            }
            Cmd::PushMask { luminance, inverted } => {
                // A mask's own drawing isn't faded by the opacity around it: what it masks is.
                self.alphas.push(self.alpha);
                self.alpha = 1.0;
                let px = self.new_layer();
                self.layers.push(Layer {
                    px,
                    opacity: 1.0,
                    mask: LayerMask::Source {
                        luminance: *luminance,
                        inverted: *inverted,
                    },
                    filter: None,
                });
            }
            Cmd::MaskContent => {
                if let Some(Layer {
                    mask: LayerMask::Source { luminance, inverted },
                    ..
                }) = self.layers.last()
                {
                    self.alpha = self.alphas.pop().unwrap_or(1.0);
                    let (luminance, inverted) = (*luminance, *inverted);
                    let source = self.layers.pop().expect("the mask's layer");
                    let px = self.new_layer();
                    self.layers.push(Layer {
                        px,
                        opacity: 1.0,
                        mask: LayerMask::Masked {
                            px: source.px,
                            luminance,
                            inverted,
                        },
                        filter: None,
                    });
                }
            }
            Cmd::PopMask => {
                if self.layers.len() > 1 && matches!(self.layers.last(), Some(l) if !matches!(l.mask, LayerMask::None))
                {
                    self.pop_layer();
                }
            }
            Cmd::PopLayer => {
                if self.layers.len() > 1 && matches!(self.layers.last(), Some(l) if l.filter.is_none()) {
                    self.pop_layer();
                }
            }
            Cmd::PushFilter(steps) => self.push_filter(steps),
            Cmd::Backdrop { rect, steps } => self.backdrop(rect, steps),
            Cmd::PopFilter => self.pop_filter(),
            Cmd::PushTransform(t) => {
                let outer = self.xf();
                self.xfs.push(Xf::new(vector::concat(&outer.fwd, t)));
            }
            Cmd::PopTransform => {
                if self.xfs.len() > 1 {
                    self.xfs.pop();
                }
            }
            Cmd::Image {
                image,
                region,
                tint,
                tile,
                shape,
                smooth,
                joins,
            } => self.image(image, *region, *tint, tile, shape, (*smooth, *joins)),
            // `render_with` draws canvases.
            Cmd::Host { .. } => {}
            Cmd::Effect { shape, scale, call, .. } => self.effect(shape, *scale, call),
        }
    }

    /// Opens a clip whose local bounds are `r` (x0, y0, x1, y1).
    pub(crate) fn push_clip(&mut self, shape: ClipShape, r: [f32; 4]) {
        let xf = self.xf();
        let mut bounds = xf.device_bounds(r);
        if let Some(outer) = self.clips.last() {
            let o = outer.bounds;
            bounds = [
                bounds[0].max(o[0]),
                bounds[1].max(o[1]),
                bounds[2].min(o[2]),
                bounds[3].min(o[3]),
            ];
        }
        self.clips.push(Clip { shape, xf, bounds });
    }

    /// A canvas: the host's image over its region. Through a transform that turns or stretches it, a canvas fills
    /// its box's bounds.
    pub(crate) fn host(&mut self, node: NodeId, shape: &RRect, host: &mut dyn FnMut(&HostSlot) -> Option<Image>) {
        let shape = host_shape(&self.xf(), shape);
        let r = shape.rect;
        let Some(reg) = self.device_region([r.x, r.y, r.right(), r.bottom()]) else {
            return;
        };
        let (w, h) = (reg.x1 - reg.x0, reg.y1 - reg.y0);
        let slot = HostSlot {
            node,
            shape,
            region: (reg.x0 as u32, reg.y0 as u32, w as u32, h as u32),
        };
        let Some(image) = host(&slot) else { return };
        if image.width as usize != w || image.height as usize != h {
            return;
        }
        let masked =
            !shape.is_rect() || self.alpha < 1.0 || self.clips.iter().any(|c| !c.shape.is_rect() || !c.xf.moves_only());
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let p = image.pixel((x - reg.x0) as u32, (y - reg.y0) as u32);
                let a = f32::from(p[3]) / 255.0;
                let c = [0, 1, 2].map(|i| f32::from(p[i]) / 255.0 * a);
                let color = [c[0], c[1], c[2], a];
                if masked {
                    self.put(x, y, color, coverage(&shape, &Xf::IDENTITY, x, y));
                } else {
                    let w = self.w;
                    blend(&mut self.layers.last_mut().expect("layer").px[y * w + x], color, 1.0);
                }
            }
        }
    }

    /// An effect's frame at the list's time, inside its bounds and the clips' (cut square, as the GPU renderer
    /// cuts it with a scissor), each of its shapes blended in turn.
    pub(crate) fn effect(&mut self, shape: &RRect, scale: f32, call: &sprig_fx::effect::Call) {
        let shape = host_shape(&self.xf(), shape);
        let s = if scale > 0.0 { scale } else { 1.0 };
        let r = shape.rect;
        let page = RRect::new(
            crate::Rect::new(r.x / s, r.y / s, r.w / s, r.h / s),
            shape.radii.map(|v| v / s),
        );
        let Some(reg) = self.device_region(call.bounds(&page).map(|v| v * s)) else {
            return;
        };
        let mut fx = std::mem::take(&mut self.fx);
        fx.clear();
        call.paint(&mut fx, page, self.time);
        let at = sprig_fx::cpu::Placement {
            offset: [0.0, 0.0],
            scale: s,
        };
        let region = [reg.x0, reg.y0, reg.x1, reg.y1].map(|v| v as u32);
        let (w, alpha) = (self.w, self.alpha);
        let px = &mut self.layers.last_mut().expect("layer").px;
        sprig_fx::cpu::each_pixel(&fx, at, region, |x, y, c| {
            let d = &mut px[y as usize * w + x as usize];
            blend(d, c, alpha);
            // A target holds no more than 1: light added past it is lost, as on the GPU.
            *d = d.map(|v| v.min(1.0));
        });
        self.fx = fx;
    }

    pub(crate) fn pop_layer(&mut self) {
        let top = self.layers.pop().expect("layer");
        let (w, l) = (self.w, self.limit);
        let dst = &mut self.layers.last_mut().expect("base layer").px;
        for y in l.y0..l.y1 {
            let row = y * w + l.x0..y * w + l.x1;
            match &top.mask {
                LayerMask::None => {
                    for (d, s) in dst[row.clone()].iter_mut().zip(&top.px[row]) {
                        if s[3] > 0.0 {
                            blend(d, *s, top.opacity);
                        }
                    }
                }
                // A mask that's never shown its content shows nothing.
                LayerMask::Source { .. } => {}
                LayerMask::Masked {
                    px,
                    luminance,
                    inverted,
                } => {
                    for ((d, s), m) in dst[row.clone()].iter_mut().zip(&top.px[row.clone()]).zip(&px[row]) {
                        if s[3] > 0.0 {
                            blend(d, *s, top.opacity * mask_value(*m, *luminance, *inverted));
                        }
                    }
                }
            }
        }
        self.keep(top);
    }

    /// The pixels a shape whose local bounds are `r` (x0, y0, x1, y1) may touch, inside the canvas and the clips.
    pub(crate) fn region(&self, r: [f32; 4]) -> Option<Region> {
        self.device_region(self.xf().device_bounds(r))
    }

    /// [`Raster::region`] for device pixels `x0, y0, x1, y1`.
    pub(crate) fn device_region(&self, [mut x0, mut y0, mut x1, mut y1]: [f32; 4]) -> Option<Region> {
        if let Some(c) = self.clips.last() {
            x0 = x0.max(c.bounds[0]);
            y0 = y0.max(c.bounds[1]);
            x1 = x1.min(c.bounds[2]);
            y1 = y1.min(c.bounds[3]);
        }
        let r = Region {
            x0: x0.floor().max(0.0) as usize,
            y0: y0.floor().max(0.0) as usize,
            x1: (x1.ceil().max(0.0) as usize).min(self.w),
            y1: (y1.ceil().max(0.0) as usize).min(self.h),
        };
        if r.x0 >= r.x1 || r.y0 >= r.y1 {
            return None;
        }
        self.touched.set(Region::union(self.touched.get(), Some(r)));
        let l = self.limit;
        let r = Region {
            x0: r.x0.max(l.x0),
            y0: r.y0.max(l.y0),
            x1: r.x1.min(l.x1),
            y1: r.y1.min(l.y1),
        };
        if r.x0 >= r.x1 || r.y0 >= r.y1 {
            return None;
        }
        self.drawn.set(Region::union(self.drawn.get(), Some(r)));
        Some(r)
    }

    pub(crate) fn clip_coverage(&self, x: usize, y: usize) -> f32 {
        let mut c = 1.0;
        for clip in &self.clips {
            c *= match &clip.shape {
                ClipShape::Rect(r) => coverage(r, &clip.xf, x, y),
                ClipShape::Mask { mask, at, .. } => {
                    let [lx, ly] = local(&clip.xf, x, y);
                    bilinear(mask, lx - at[0] - 0.5, ly - at[1] - 0.5)
                }
            };
            if c <= 0.0 {
                break;
            }
        }
        c
    }

    pub(crate) fn put(&mut self, x: usize, y: usize, color: [f32; 4], cov: f32) {
        let cov = cov * self.alpha * self.clip_coverage(x, y);
        if cov > 0.0 {
            let w = self.w;
            let px = &mut self.layers.last_mut().expect("layer").px[y * w + x];
            blend(px, color, cov);
        }
    }

    pub(crate) fn fill(&mut self, shape: &RRect, paint: &Paint) {
        let r = shape.rect;
        let Some(reg) = self.region([r.x, r.y, r.right(), r.bottom()]) else {
            return;
        };
        let xf = self.xf();
        let solid = match paint {
            Paint::Solid(c) => Some(premul(*c)),
            _ => None,
        };
        // A gradient's tile, where it ends inside the shape: an edge of its own (paint.wgsl `tile_cut`).
        let cut = match paint {
            Paint::Linear { tile, .. } | Paint::Radial { tile, .. } | Paint::Conic { tile, .. } => {
                tile.and_then(|t| t.cut(r)).map(|c| RRect::new(c, [0.0; 4]))
            }
            Paint::Solid(_) => None,
        };
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let mut cov = coverage(shape, &xf, x, y);
                if let Some(c) = &cut {
                    cov *= coverage(c, &xf, x, y);
                }
                if cov <= 0.0 {
                    continue;
                }
                let color = solid.unwrap_or_else(|| {
                    let [lx, ly] = local(&xf, x, y);
                    paint_at(paint, lx, ly)
                });
                self.put(x, y, color, cov);
            }
        }
    }

    pub(crate) fn image(
        &mut self,
        image: &sprig_image::Image,
        region: [u32; 4],
        tint: [u8; 4],
        tile: &Tile,
        shape: &RRect,
        (smooth, joins): (bool, [bool; 4]),
    ) {
        if !(tile.size[0] > 0.0 && tile.size[1] > 0.0) {
            return;
        }
        let r = shape.rect;
        let Some(reg) = self.region([r.x, r.y, r.right(), r.bottom()]) else {
            return;
        };
        let xf = self.xf();
        let s = image_sampling(image, region, tile, xf.scale, smooth);
        let rgba = image.rgba(s.level);
        let tint = tint_factors(tint);
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let cov = joined_coverage(shape, joins, &xf, x, y);
                if cov <= 0.0 {
                    continue;
                }
                let c = image_color(rgba, &s, tile, local(&xf, x, y));
                self.put(x, y, std::array::from_fn(|k| c[k] * tint[k]), cov);
            }
        }
    }

    pub(crate) fn border(&mut self, outer: &RRect, widths: [f32; 4], colors: [Color; 4], dash: [Dash; 4]) {
        let inner = outer.inset(widths);
        let r = outer.rect;
        let Some(reg) = self.region([r.x, r.y, r.right(), r.bottom()]) else {
            return;
        };
        let xf = self.xf();
        let colors = colors.map(premul);
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let mut cov = coverage(outer, &xf, x, y) - coverage(&inner, &xf, x, y);
                if cov <= 0.0 {
                    continue;
                }
                let [px, py] = local(&xf, x, y);
                // The side whose edge is nearest, measured in that side's widths: the corners split on the
                // diagonal from the outer to the inner corner.
                let d = [
                    (py - r.y) / widths[0],
                    (r.right() - px) / widths[1],
                    (r.bottom() - py) / widths[2],
                    (px - r.x) / widths[3],
                ];
                let mut side = 0;
                for i in 1..4 {
                    if widths[i] > 0.0 && (widths[side] <= 0.0 || d[i] < d[side]) {
                        side = i;
                    }
                }
                match dash[side] {
                    Dash::Solid => {}
                    Dash::Dashed => {
                        let w = widths[side].max(1.0);
                        let dash = 3.0 * w;
                        let t = if side % 2 == 0 { px - r.x } else { py - r.y };
                        let corner = if side % 2 == 0 { widths[3] } else { widths[0] };
                        if t > corner && (t - corner).rem_euclid(2.0 * dash) >= dash {
                            continue;
                        }
                    }
                    Dash::Dotted => {
                        // Along the side from its start, and in from its outer edge.
                        let (along, across, len) = match side {
                            0 => (px - r.x, py - r.y, r.w),
                            1 => (py - r.y, r.right() - px, r.h),
                            2 => (px - r.x, r.bottom() - py, r.w),
                            _ => (py - r.y, px - r.x, r.h),
                        };
                        cov = cov.min(dot_coverage(along, across, widths[side], len));
                        if cov <= 0.0 {
                            continue;
                        }
                    }
                }
                self.put(x, y, colors[side], cov);
            }
        }
    }

    pub(crate) fn shadow(&mut self, shape: &RRect, color: Color, sigma: f32, clip_out: &RRect) {
        let pad = 3.0 * sigma + 1.0;
        let r = shape.rect;
        let Some(reg) = self.region([r.x - pad, r.y - pad, r.right() + pad, r.bottom() + pad]) else {
            return;
        };
        let xf = self.xf();
        let c = premul(color);
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let outside = 1.0 - coverage(clip_out, &xf, x, y);
                if outside <= 0.0 {
                    continue;
                }
                let v = shadow_value(shape, sigma, &xf, x, y);
                if v > 0.0 {
                    self.put(x, y, c, v * outside);
                }
            }
        }
    }

    pub(crate) fn inset_shadow(&mut self, shape: &RRect, hole: &RRect, color: Color, sigma: f32) {
        let r = shape.rect;
        let Some(reg) = self.region([r.x, r.y, r.right(), r.bottom()]) else {
            return;
        };
        let xf = self.xf();
        let c = premul(color);
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let inside = coverage(shape, &xf, x, y);
                if inside <= 0.0 {
                    continue;
                }
                let v = 1.0 - shadow_value(hole, sigma, &xf, x, y);
                if v > 0.0 {
                    self.put(x, y, c, v * inside);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn glyph_run(
        &mut self,
        engine: &mut dyn GlyphSource,
        font: FontId,
        size: f32,
        color: Color,
        [skew, blur]: [f32; 2],
        origin: [f32; 2],
        glyphs: &[GlyphPos],
    ) {
        let c = premul(color);
        if draws_from_fields(size, self.xf().scale, blur) {
            self.field_run(engine, font, size, c, skew, origin, glyphs);
            return;
        }
        for g in glyphs {
            let (ox, oy, sub) = snap_glyph_at(origin, g.x, g.y);
            let key = (font, g.glyph, size.to_bits(), sub, skew.to_bits(), blur.to_bits());
            // Out of the cache while drawing, so blending can borrow the raster.
            let mask = match self.glyphs.remove(&key) {
                Some(m) => m,
                None => blur_mask(glyph_mask(engine, font, g.glyph, size, skew, sub), blur),
            };
            self.mask(&mask, ox as i32 + mask.x, oy as i32 + mask.y, c, None);
            self.glyphs.insert(key, mask);
        }
    }

    /// [`Raster::glyph_run`] for a run drawn from its glyphs' distance fields ([`draws_from_fields`]): each at its
    /// own place, not snapped to pixels, a field texel [`FIELD_EM`]th of an em.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn field_run(
        &mut self,
        engine: &mut dyn GlyphSource,
        font: FontId,
        size: f32,
        c: [f32; 4],
        skew: f32,
        origin: [f32; 2],
        glyphs: &[GlyphPos],
    ) {
        let k = size / FIELD_EM;
        for g in glyphs {
            let key = (font, g.glyph, skew.to_bits());
            let field = match self.fields.remove(&key) {
                Some(f) => f,
                None => glyph_field(engine, font, g.glyph, skew),
            };
            if field.w > 0 {
                let at = field_corner(origin, g, &field, k);
                self.field(&field, at, size, c);
            }
            self.fields.insert(key, field);
        }
    }

    /// Blends `c` through a glyph's distance field whose top-left corner is at `at`, drawn `size` pixels to the em.
    pub(crate) fn field(&mut self, field: &GlyphField, at: [f32; 2], size: f32, c: [f32; 4]) {
        let k = size / FIELD_EM;
        let (w, h) = (field.w as f32 * k, field.h as f32 * k);
        let Some(reg) = self.region([at[0], at[1], at[0] + w, at[1] + h]) else {
            return;
        };
        let xf = self.xf();
        let texels = FIELD_EM / size;
        let px_per_texel = xf.scale / texels;
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let [lx, ly] = local(&xf, x, y);
                let rgb = field.sample((lx - at[0]) * texels - 0.5, (ly - at[1]) * texels - 0.5);
                let a = field_coverage(rgb, px_per_texel);
                if a > 0.0 {
                    self.put(x, y, c, a);
                }
            }
        }
    }

    pub(crate) fn path(&mut self, path: &Path, t: &Transform, style: &PathStyle, brush: &Brush) {
        let (ox, oy, sub) = snap_path(t);
        let key = vector::mask_key(path, t, sub, style);
        let mask = match self.paths.remove(&key) {
            Some(m) => m,
            None => path_mask(path, t, style, sub),
        };
        let (mx, my) = (ox as i32 + mask.x, oy as i32 + mask.y);
        match brush {
            Brush::Solid(c) => self.mask(&mask, mx, my, premul(*c), None),
            Brush::Gradient(g) => {
                if let Some(to_unit) = g.to_unit_through(t) {
                    let g = PathGradient {
                        to_unit,
                        ..(**g).clone()
                    };
                    self.mask(&mask, mx, my, [0.0; 4], Some(&g));
                }
            }
        }
        self.paths.insert(key, mask);
    }

    /// Blends `c`, or `gradient` when there is one, through `mask`, with its top-left pixel at (`mx`, `my`) in
    /// local coordinates. Through a transform that doesn't land it on whole pixels, the mask is filtered
    /// bilinearly.
    pub(crate) fn mask(&mut self, mask: &GlyphMask, mx: i32, my: i32, c: [f32; 4], gradient: Option<&PathGradient>) {
        let color = |xf: &Xf, x: usize, y: usize| match gradient {
            None => c,
            Some(g) => sample(&g.stops, g.t(local(xf, x, y))),
        };
        let (mw, mh) = (mask.w as i32, mask.h as i32);
        let Some(reg) = self.region([mx as f32, my as f32, (mx + mw) as f32, (my + mh) as f32]) else {
            return;
        };
        let xf = self.xf();
        if xf.whole_pixels() {
            let (mx, my) = (mx + xf.fwd[4] as i32, my + xf.fwd[5] as i32);
            for y in reg.y0..reg.y1 {
                let row = (y as i32 - my) as usize;
                for x in reg.x0..reg.x1 {
                    let a = mask.cov[row * mask.w + (x as i32 - mx) as usize];
                    if a > 0.0 {
                        self.put(x, y, color(&xf, x, y), a);
                    }
                }
            }
            return;
        }
        for y in reg.y0..reg.y1 {
            for x in reg.x0..reg.x1 {
                let [lx, ly] = local(&xf, x, y);
                let a = bilinear(mask, lx - mx as f32 - 0.5, ly - my as f32 - 0.5);
                if a > 0.0 {
                    self.put(x, y, color(&xf, x, y), a);
                }
            }
        }
    }
}
