//! Building one command: shapes, glyph runs, images, host slots and effects.

use super::*;

impl Build {
    /// Draws `cmd`, of a list whose glyphs are `all_glyphs`.
    pub(crate) fn cmd(&mut self, cmd: &Cmd, all_glyphs: &[GlyphPos], atlas: &mut Atlas, engine: &mut dyn GlyphSource) {
        match cmd {
            Cmd::Fill { shape, paint } => {
                let r = shape.rect;
                let mut inst = Instance {
                    rect: rect4(shape),
                    radii: shape.radii,
                    ..Instance::default()
                };
                match paint {
                    Paint::Solid(c) => {
                        inst.kind = FILL;
                        inst.color = pack(*c);
                    }
                    Paint::Linear {
                        start,
                        end,
                        stops,
                        repeat,
                        tile,
                    } => {
                        inst.kind = LINEAR;
                        inst.aux0 = [start[0], start[1], end[0], end[1]];
                        gradient_tile(&mut inst, *repeat, tile);
                        (inst.stops, inst.flags) = self.stops(stops);
                    }
                    Paint::Radial {
                        center,
                        radius,
                        stops,
                        repeat,
                        tile,
                    } => {
                        inst.kind = RADIAL;
                        inst.aux0 = [center[0], center[1], radius[0], radius[1]];
                        gradient_tile(&mut inst, *repeat, tile);
                        (inst.stops, inst.flags) = self.stops(stops);
                    }
                    Paint::Conic {
                        center,
                        from,
                        stops,
                        repeat,
                        tile,
                    } => {
                        inst.kind = CONIC;
                        inst.aux0 = [center[0], center[1], *from, 0.0];
                        gradient_tile(&mut inst, *repeat, tile);
                        (inst.stops, inst.flags) = self.stops(stops);
                    }
                }
                self.push(inst, [r.x, r.y, r.right(), r.bottom()]);
            }
            Cmd::Border {
                outer,
                widths,
                colors,
                dash,
            } => {
                let r = outer.rect;
                let mut flags = dash_flags(dash);
                let (mut color, mut aux1) = (0, colors.map(|c| c.0));
                if aux1.iter().all(|&c| c == aux1[0]) {
                    (color, aux1) = (aux1[0], [0; 4]);
                    flags |= ONE_COLOR;
                }
                self.push(
                    Instance {
                        kind: BORDER,
                        rect: rect4(outer),
                        radii: outer.radii,
                        aux0: *widths,
                        aux1,
                        color,
                        flags,
                        ..Instance::default()
                    },
                    [r.x, r.y, r.right(), r.bottom()],
                );
            }
            Cmd::Shadow {
                shape,
                color,
                sigma,
                clip_out,
            } => {
                let r = shape.rect;
                let pad = 3.0 * sigma + 1.0;
                self.push(
                    Instance {
                        kind: SHADOW,
                        rect: rect4(shape),
                        radii: shape.radii,
                        aux0: rect4(clip_out),
                        aux1: clip_out.radii.map(f32::to_bits),
                        color: pack(*color),
                        param: *sigma,
                        ..Instance::default()
                    },
                    [r.x - pad, r.y - pad, r.right() + pad, r.bottom() + pad],
                );
            }
            Cmd::InsetShadow {
                shape,
                hole,
                color,
                sigma,
            } => {
                let r = shape.rect;
                self.push(
                    Instance {
                        kind: INSET,
                        rect: rect4(shape),
                        radii: shape.radii,
                        aux0: rect4(hole),
                        aux1: hole.radii.map(f32::to_bits),
                        color: pack(*color),
                        param: *sigma,
                        ..Instance::default()
                    },
                    [r.x, r.y, r.right(), r.bottom()],
                );
            }
            Cmd::Glyphs {
                font,
                size,
                color,
                skew,
                blur,
                origin,
                glyphs: run,
            } => {
                let glyphs = &all_glyphs[run.range()];
                let color = pack(*color);
                let scale = if self.xform == 0 { 1.0 } else { self.xf().scale };
                if sprig_text::draws_from_fields(*size, scale, *blur) {
                    self.field_run(atlas, engine, (*font, *size, *skew), *origin, glyphs, color);
                    return;
                }
                let start = self.hot.len();
                if self.patch.is_none() {
                    self.run_key = glyph_key(*font, *size, [*skew, *blur], glyphs);
                    if self.moved_run(*origin, color) {
                        let drawn = (self.hot.len() - start) as u32;
                        self.push_spare(self.run_spare(drawn));
                        return;
                    }
                }
                // Built afresh, the run's records go straight on the end, and are placed in a pass all at once
                // when the clip holds every one (most text). Patched with other glyphs than before (text that
                // changed), they go straight into the command's slots, when it has room for every glyph, and are
                // placed the same way. Otherwise each goes in its slot, compared with what was there.
                let direct = match &self.patch {
                    None => Some(start),
                    Some(p) if p.changed && glyphs.len() <= p.end - p.at => Some(p.at),
                    Some(_) => None,
                };
                let mut at = direct.unwrap_or(0);
                let mut bounds = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
                let face = atlas.face(*font, *size, [*skew, *blur]);
                // As `snap_glyph_at`, with the origin rounded once.
                let [rx, ry] = match &self.patch {
                    Some(p) => p.run_at,
                    None => run_at(*origin),
                };
                // Written straight to their slots, glyphs the face has slots for already go through a loop of
                // their own, its page table looked up once; the rest from the first it lacks go the long way.
                let mut rest = glyphs;
                if let Some(from) = direct {
                    // Into the command's slots, or onto the end made room for and cut back to what was written.
                    let end = match &self.patch {
                        Some(p) => p.end,
                        None => {
                            self.hot.resize(from + glyphs.len(), Hot::default());
                            self.hot.len()
                        }
                    };
                    let head = (self.clip, self.xform);
                    let out = &mut self.hot[from..end];
                    let (taken, wrote) = known_glyphs(glyphs, &atlas.dense[face], (rx, ry), head, out, &mut bounds);
                    at = from + wrote;
                    if self.patch.is_none() {
                        self.hot.truncate(at);
                    }
                    rest = &glyphs[taken..];
                }
                for g in rest {
                    let (sx, sy, sub) = snap_glyph(g.x, g.y);
                    let (ox, oy) = (sx + rx, sy + ry);
                    let known = atlas.known_glyph(face, g.glyph, sub).ok_or(());
                    let style = [*skew, *blur];
                    let slot = match known.or_else(|()| {
                        self.room(atlas, |a| a.face_glyph(face, engine, *font, g.glyph, *size, style, sub))
                    }) {
                        Ok(Some(s)) => s,
                        Ok(None) => continue,
                        Err(()) => {
                            self.full = true;
                            continue;
                        }
                    };
                    if direct.is_some() {
                        self.direct_glyph(&mut at, &mut bounds, (ox, oy), slot);
                    } else {
                        let (x, y) = (ox + slot.x, oy + slot.y);
                        self.push_glyph([x, y, slot.w, slot.h], slot.u(), slot.v(), color);
                    }
                }
                if let Some(from) = direct {
                    let whole = self.place_run(from, at, bounds, color);
                    if self.patch.is_none() && whole {
                        self.run_whole = (at - from) as u32;
                    }
                }
                // Room to grow: text that changes (a counter, a clock) is patched in place while it fits.
                let drawn = (self.hot.len() - start) as u32;
                self.push_spare(self.run_spare(drawn));
            }
            Cmd::Path {
                path,
                transform,
                style,
                brush,
            } => {
                let (ox, oy, sub) = snap_path(transform);
                let key = vector::mask_key(path, transform, sub, style);
                let known = atlas.known_path(&key).ok_or(());
                let slot = match known.or_else(|()| self.room(atlas, |a| a.path(key, path, transform, style, sub))) {
                    Ok(Some(s)) => s,
                    Ok(None) => {
                        // Always one instance, so a path that comes into view is patched in place.
                        self.push_spare(1);
                        return;
                    }
                    Err(()) => {
                        self.full = true;
                        self.push_spare(1);
                        return;
                    }
                };
                let (x, y) = (ox + slot.x, oy + slot.y);
                let (w, h) = (slot.w, slot.h);
                let mut inst = Instance {
                    kind: GLYPH,
                    rect: [x, y, w, h],
                    aux0: [slot.u() as f32, slot.v() as f32, 0.0, 0.0],
                    ..Instance::default()
                };
                match brush {
                    Brush::Solid(c) => inst.color = pack(*c),
                    Brush::Gradient(g) => {
                        // The mask's coverage, painted with the gradient (`path_paint` in paint.wgsl): the matrix
                        // to unit space in radii and aux0.zw, the focal point and spread in aux1.
                        let Some(u) = g.to_unit_through(transform) else {
                            self.push_spare(1);
                            return;
                        };
                        inst.radii = [u[0], u[1], u[2], u[3]];
                        inst.aux0[2..].copy_from_slice(&u[4..]);
                        let [fx, fy] = g.focal.unwrap_or([0.0; 2]);
                        let spread = match g.spread {
                            Spread::Pad => 0,
                            Spread::Reflect => 1,
                            Spread::Repeat => 2,
                        };
                        inst.aux1 = [fx.to_bits(), fy.to_bits(), u32::from(g.focal.is_some()), spread];
                        (inst.stops, inst.flags) = self.stops(&g.stops);
                    }
                }
                self.push(inst, [x, y, x + w, y + h]);
            }
            Cmd::PushClip(c) => {
                // Inside a transform that moves, its bounds are those around it: the shader clips to its rect.
                let moving = self.in_motion();
                let bounds = if moving {
                    self.clip_bounds()
                } else {
                    let r = c.rect;
                    let device = self.xf().device_bounds([r.x, r.y, r.right(), r.bottom()]);
                    intersect(self.clip_bounds(), device)
                };
                self.clips.push(ClipRecord {
                    rect: rect4(c),
                    radii: c.radii,
                    bounds,
                    parent: self.clip,
                    xform: self.xform,
                    alpha: self.clips[self.clip as usize].alpha,
                    flags: 0,
                });
                self.clip = self.clips.len() as u32 - 1;
                if !moving {
                    self.bounds_through_transforms();
                }
            }
            Cmd::PushClipPath(c) => {
                self.pin_motions();
                let record = self.mask_clip(c, atlas);
                self.clips.push(record);
                self.clip = self.clips.len() as u32 - 1;
                self.bounds_through_transforms();
            }
            Cmd::PushTransform(t) => {
                if self.patch.is_some() {
                    return;
                }
                let xf = compose(&self.xf(), t);
                self.xforms.push(XformRecord::of(&xf));
                self.xf_info.push(XfInfo {
                    parent: self.xform,
                    local: *t,
                    xf,
                    relative: false,
                    simple: true,
                    moving: self.moving,
                });
                self.xform = self.xf_info.len() as u32 - 1;
            }
            Cmd::PopTransform => {
                let k = self.xform as usize;
                // One that only moves, with no transform inside, moves from its parent (unless a transition
                // moves it otherwise).
                if self.patch.is_none()
                    && k + 1 == self.xf_info.len()
                    && !self.xf_info[k].moving
                    && vector::is_translation(&self.xf_info[k].local)
                {
                    self.xf_info[k].relative = true;
                    self.xforms[k] = XformRecord::at(&self.xf_info, k);
                }
                self.xform = self.xf_info[k].parent;
            }
            Cmd::PopClip => {
                self.clip = self.clips[self.clip as usize].parent;
            }
            Cmd::PushLayer { opacity } => {
                // Inside a transform that moves, it covers its clips (see `pop_layer`).
                if !self.in_motion() {
                    self.bounds_through_transforms();
                }
                let index = self.passes.len();
                // Bounded by its parent until it closes and its contents are known.
                let bounds = self.passes[self.open.last().expect("the root pass is open").0].bounds;
                let items = self.item_pool.pop().unwrap_or_default();
                self.passes.push(Pass {
                    bounds,
                    items,
                    composited: false,
                    target: 0,
                    offset: [0; 2],
                    late: false,
                });
                self.open.push((index, *opacity, [0.0; 4], self.records.len()));
            }
            Cmd::PushFilter(steps) => self.push_filter(steps),
            Cmd::PopFilter => self.pop_filter(),
            Cmd::Backdrop { steps, .. } => self.backdrop(steps),
            Cmd::PushOpacity { opacity } => {
                // A record of its own, that the shader multiplies the alpha of what's inside by (`fade_of` in
                // paint.wgsl): no pass. Its transition is the one tied to it, which `build` gives it.
                let record = ClipRecord::fade(*opacity, 0, self.clip, &self.clips, self.xform);
                self.clips.push(record);
                self.clip = self.clips.len() as u32 - 1;
            }
            Cmd::PopOpacity => {
                if self.clips[self.clip as usize].flags & FADES != 0 {
                    self.clip = self.clips[self.clip as usize].parent;
                }
            }
            Cmd::PushMask { luminance, inverted } => {
                self.pin_motions();
                self.bounds_through_transforms();
                // A mask's passes cover its clip, not just what they drew, so what's in them can move when a
                // tick patches it.
                let bounds = self.clip_pass_bounds();
                let pass = self.open_pass(bounds);
                self.passes[pass].composited = bounds.is_some();
                self.masks.push(MaskOpen {
                    pass,
                    drawn: bounds,
                    content: false,
                    luminance: *luminance,
                    inverted: *inverted,
                });
                // The mask itself isn't faded by the opacity around it, only what it masks (as in cpu.rs).
                if self.clips[self.clip as usize].alpha != 0 {
                    let mut record = ClipRecord::fade(1.0, 0, self.clip, &self.clips, self.xform);
                    record.alpha = 0;
                    self.clips.push(record);
                    self.clip = self.clips.len() as u32 - 1;
                }
            }
            Cmd::MaskContent => {
                self.end_mask_fade();
                self.mask_content();
            }
            Cmd::PopMask => {
                self.end_mask_fade();
                self.pop_mask();
            }
            Cmd::PopLayer => {
                if self.open.len() > 1 {
                    self.pop_layer();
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
            } => self.image(image, *region, *tint, tile, shape, (*smooth, *joins), atlas),
            Cmd::Host { node, shape } => self.host(*node, shape),
            Cmd::Effect {
                node,
                shape,
                scale,
                call,
            } => self.effect(*node, shape, *scale, call),
        }
    }

    /// An image: its shape, filled with the level of it [`image_sampling`] picks, as large as the image atlas
    /// takes (a coarser level, for one bigger than its limit), sampled in paint.wgsl as [`image_color`] does: only
    /// `region` of it, multiplied by `tint`; its sides `joins` meets another image at, each pixel there wholly one's.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn image(
        &mut self,
        image: &Arc<Image>,
        region: [u32; 4],
        tint: [u8; 4],
        tile: &Tile,
        shape: &RRect,
        (smooth, joins): (bool, [bool; 4]),
        atlas: &mut Atlas,
    ) {
        if !(tile.size[0] > 0.0 && tile.size[1] > 0.0) {
            return;
        }
        let mut s = image_sampling(image, region, tile, self.xf().scale, smooth);
        let limit = atlas.images.limit;
        let too_big = |level: u32| {
            let (w, h) = image.level_size(level);
            w > limit || h > limit
        };
        if s.level + 1 < image.levels() && too_big(s.level) {
            let mut level = s.level + 1;
            while level + 1 < image.levels() && too_big(level) {
                level += 1;
            }
            s = level_sampling(image, region, tile, level, false);
        }
        let uv = match if image.texture_key().is_some() {
            Ok(0)
        } else {
            self.image_room(atlas, image, s.level)
        } {
            Ok(uv) => uv,
            Err(()) => {
                self.images_full = true;
                return;
            }
        };
        let (lw, lh) = s.size;
        let uv = uv + (s.offset.0 | s.offset.1 << 16);
        let texels = s.texels;
        let flags = [0, IMAGE_NEAREST][usize::from(s.nearest)]
            | [0, IMAGE_REPEAT_X][usize::from(tile.repeat[0])]
            | [0, IMAGE_REPEAT_Y][usize::from(tile.repeat[1])]
            | (0..4).filter(|&k| joins[k]).fold(0, |f, k| f | IMAGE_JOIN_TOP << k);
        let r = shape.rect;
        let instance = self.hot.len() as u32;
        self.push(
            Instance {
                kind: IMAGE,
                rect: rect4(shape),
                radii: shape.radii,
                aux0: [tile.origin[0], tile.origin[1], texels[0], texels[1]],
                aux1: [uv, lw | lh << 16, flags, u32::from_le_bytes(tint)],
                ..Instance::default()
            },
            [r.x, r.y, r.right(), r.bottom()],
        );
        if image.texture_key().is_some() && self.patch.is_none() {
            self.composite(PassItem::Image(Arc::clone(image), instance), instance);
        }
    }

    /// A glyph run drawn from its glyphs' distance fields (see [`sprig_text::draws_from_fields`]), as the CPU's
    /// `Raster::field_run` draws it: a [`FIELD`] instance a glyph, at its own place. It gets no spare instances:
    /// one with no cold record can't take a field's.
    pub(crate) fn field_run(
        &mut self,
        atlas: &mut Atlas,
        engine: &mut dyn GlyphSource,
        (font, size, skew): (FontId, f32, f32),
        origin: [f32; 2],
        glyphs: &[GlyphPos],
        color: u32,
    ) {
        let k = size / sprig_text::FIELD_EM;
        let texels = sprig_text::FIELD_EM / size;
        for g in glyphs {
            let mut got = atlas.field(engine, font, g.glyph, skew);
            while got.is_err() && atlas.images.evict() {
                got = atlas.field(engine, font, g.glyph, skew);
            }
            let slot = match got {
                Ok(Some(s)) => s,
                Ok(None) => continue,
                Err(()) => {
                    self.images_full = true;
                    return;
                }
            };
            let (x, y) = (origin[0] + g.x + slot.x as f32 * k, origin[1] + g.y + slot.y as f32 * k);
            let (w, h) = ((slot.size & 0xffff) as f32 * k, (slot.size >> 16) as f32 * k);
            self.push(
                Instance {
                    kind: FIELD,
                    rect: [x, y, w, h],
                    aux0: [0.0, 0.0, texels, texels],
                    aux1: [slot.uv, slot.size, 0, 0],
                    color,
                    ..Instance::default()
                },
                [x, y, x + w, y + h],
            );
        }
    }

    /// An image level's corner in the image atlas, letting the pages this build hasn't drawn from go while it
    /// finds no room (only in a full build: see [`ImageAtlas::evict`]).
    pub(crate) fn image_room(&mut self, atlas: &mut Atlas, image: &Arc<Image>, level: u32) -> Result<u32, ()> {
        let mut got = atlas.images.slot(image, level);
        while got.is_err() && atlas.images.evict() {
            got = atlas.images.slot(image, level);
        }
        got
    }

    /// A canvas: drawn straight into the pass it's in, or into a texture of its own that's composited with its
    /// rounded corners and clips.
    pub(crate) fn host(&mut self, node: NodeId, shape: &RRect) {
        if self.patch.is_some() {
            return;
        }
        self.pin_motions();
        let shape = &host_shape(&self.xf(), shape);
        let parent = self.open.last().expect("the root pass is open").0;
        let bounds = host_bounds(shape, self.clip_bounds(), self.passes[parent].bounds);
        // One inside a fade has a texture of its own too, as its composite is faded.
        let masked = !shape.is_rect() || self.clip_rounded() || self.clips[self.clip as usize].alpha != 0;
        // One drawn straight into its pass moves with the transforms around it when a patch changes them (see
        // `try_patch`); one out of view, or with a texture of its own, is where they are now.
        if masked || bounds.is_none() {
            self.bounds_through_transforms();
        }
        let Some(bounds) = bounds else {
            return;
        };
        let index = self.hosts.len();
        let cmd = self.records.len();
        if !masked {
            self.grow_drawn(bounds.map(|v| v as f32));
            self.hosts.push(HostSlot {
                node,
                shape: *shape,
                bounds,
                pass: parent,
                cmd,
                masked,
                effect: None,
            });
            self.passes[parent].items.push(PassItem::Host(index));
            return;
        }
        let pass = self.passes.len();
        let mut items = self.item_pool.pop().unwrap_or_default();
        items.push(PassItem::Host(index));
        self.passes.push(Pass {
            bounds,
            items,
            composited: true,
            target: 0,
            offset: [0; 2],
            late: false,
        });
        self.hosts.push(HostSlot {
            node,
            shape: *shape,
            bounds,
            pass,
            cmd,
            masked,
            effect: None,
        });
        let instance = self.hot.len() as u32;
        let r = shape.rect;
        self.push(
            Instance {
                kind: HOST,
                rect: rect4(shape),
                radii: shape.radii,
                aux0: [bounds[0] as f32, bounds[1] as f32, 0.0, 0.0],
                ..Instance::default()
            },
            [r.x, r.y, r.right(), r.bottom()],
        );
        self.composite(PassItem::Layer(pass, instance), instance);
    }

    /// An effect: drawn straight into the pass it's in, around its border box, clipped to the clip's bounds
    /// (not its rounded corners), and faded by the opacities around it as they are when its shapes are made.
    pub(crate) fn effect(&mut self, node: NodeId, shape: &RRect, scale: f32, call: &Arc<sprig_fx::effect::Call>) {
        if self.patch.is_some() {
            return;
        }
        self.pin_motions();
        let shape = host_shape(&self.xf(), shape);
        let parent = self.open.last().expect("the root pass is open").0;
        let bounds = host_bounds(
            &shape.outset(call.reach * scale),
            self.clip_bounds(),
            self.passes[parent].bounds,
        );
        let Some(bounds) = bounds else {
            self.bounds_through_transforms();
            return;
        };
        let index = self.hosts.len();
        self.grow_drawn(bounds.map(|v| v as f32));
        self.hosts.push(HostSlot {
            node,
            shape,
            bounds,
            pass: parent,
            cmd: self.records.len(),
            masked: false,
            effect: Some(EffectPart {
                call: call.clone(),
                scale,
                instances: 0..0,
            }),
        });
        self.passes[parent].items.push(PassItem::Effect(index));
    }
}

/// A border's flags for its dashed and dotted sides.
fn dash_flags(dash: &[Dash; 4]) -> u32 {
    dash.iter().enumerate().fold(0, |f, (i, d)| match d {
        Dash::Solid => f,
        Dash::Dashed => f | (1 << i),
        Dash::Dotted => f | (DOTTED << i),
    })
}

/// The color `cmd` draws its one instance in, when that instance, `hot` (the rest of it in `colds`), is what
/// it draws in all but its color: a solid fill or a one-color border that only changed color (a theme, a hover).
#[inline]
pub(crate) fn only_recolored(cmd: &Cmd, hot: &Hot, colds: &[Cold]) -> Option<u32> {
    let (kind, rect, rest, color) = match cmd {
        Cmd::Fill {
            shape,
            paint: Paint::Solid(c),
        } => (
            FILL,
            rect4(shape),
            Cold {
                radii: shape.radii,
                ..Cold::default()
            },
            pack(*c),
        ),
        Cmd::Border {
            outer,
            widths,
            colors,
            dash,
        } if colors.iter().all(|c| *c == colors[0]) => (
            BORDER,
            rect4(outer),
            Cold {
                radii: outer.radii,
                aux0: *widths,
                flags: dash_flags(dash) | ONE_COLOR,
                ..Cold::default()
            },
            colors[0].0,
        ),
        _ => return None,
    };
    let cold = colds.get(hot.more as usize).filter(|_| hot.more != 0)?;
    (hot.kind == kind
        && hot.rect.map(f32::to_bits) == rect.map(f32::to_bits)
        && same_words(cold_words(cold), cold_words(&rest)))
    .then_some(color)
}
