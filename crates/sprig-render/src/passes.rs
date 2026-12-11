//! Passes: where each draws, the layers and masks that open them, and their order.

use super::*;

/// One drawing pass: the root target (pass 0), or a texture of its own for an opacity layer, a mask, what a mask
/// masks, or a rounded canvas. A pass's texture is the size of its bounds and starts transparent; the root target
/// is cleared to [`RenderCore::canvas`].
#[derive(Clone, Debug)]
pub struct Pass {
    /// The page pixels this pass covers, whole: x0, y0, x1, y1.
    pub bounds: [i32; 4],
    /// What it draws, in order.
    pub items: Vec<PassItem>,
    /// Whether anything draws this pass: false for a layer that turned out empty, which needs no texture.
    pub composited: bool,
    /// The texture it draws into: 0 for the frame's (the root pass's), else a layer texture, of
    /// [`RenderCore::targets`]`[target - 1]` in size.
    pub target: usize,
    /// Where its top-left corner is in its target, in pixels: the layers that share a texture each draw in a
    /// rectangle of their own, of [`Pass::size`].
    pub offset: [u32; 2],
    /// Whether it's drawn at a [`PassItem::Backdrop`], in a texture of its own, rather than before the passes
    /// that read it: a backdrop's copy, and the filter passes after it.
    pub late: bool,
}

impl Pass {
    /// The size of its texture: its bounds, at least a pixel each way.
    pub fn size(&self) -> (u32, u32) {
        let [x0, y0, x1, y1] = self.bounds;
        ((x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32)
    }
}

/// What a [`Pass`] draws, in order. Every draw is a strip of four vertices per instance, with the paint pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PassItem {
    /// These instances, with an empty texture at group 1.
    Instances(Range<u32>),
    /// An image instance whose image source is the host texture named by `image.texture_key()`.
    /// Bind that texture in place of the image atlas, draw the instance, then restore the atlas binding.
    /// The image retains an optional CPU reference, for backends without the host binding.
    Image(Arc<Image>, u32),
    /// The composite of a child layer or masked canvas: its pass index, and its compositing instance.
    Layer(usize, u32),
    /// The composite of what a mask masks: its pass, the mask's pass (none when the mask drew nothing), and the
    /// compositing instance.
    Masked(usize, Option<usize>, u32),
    /// Where the host draws: an index into the hosts.
    Host(usize),
    /// An effect's shapes, drawn with the [`sprig_fx::SHADER`] pipeline: an index for
    /// [`RenderCore::effect_place`].
    Effect(usize),
    /// A backdrop (`backdrop-filter`): an index for [`RenderCore::backdrop_copy`]. End the render pass, copy
    /// what the pass's target holds there into the backdrop's pass, draw the late passes after it in order, and
    /// go on drawing this pass over what it holds.
    Backdrop(usize),
}

/// What a [`PassItem::Backdrop`] does, from [`RenderCore::backdrop_copy`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackdropCopy {
    /// The rectangle of the target to copy, in its texels: x, y, width, height.
    pub src: [u32; 4],
    /// The pass to copy it into.
    pub pass: usize,
    /// Where in that pass's texture the copy's top-left corner goes, in its texels.
    pub dst: [u32; 2],
    /// The late passes to draw then, in order, each into its own texture.
    pub passes: Range<usize>,
}

/// A backdrop's passes: its copy, and the filter passes after it, up to `end`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BackdropPasses {
    pub(crate) copy: usize,
    pub(crate) end: usize,
}

/// A `canvas` element's slot, where the host draws, or an effect's.
#[derive(Clone, Debug)]
pub(crate) struct HostSlot {
    pub(crate) node: NodeId,
    /// Its border box in page pixels (an effect draws around it, as far as its reach).
    pub(crate) shape: RRect,
    /// The whole page pixels it may draw: x0, y0, x1, y1.
    pub(crate) bounds: [i32; 4],
    /// The pass it draws in: its own when masked, else the one it's in.
    pub(crate) pass: usize,
    /// Its display-list command.
    pub(crate) cmd: usize,
    /// Whether it draws into a texture of its own, composited with its rounded shape and clips.
    pub(crate) masked: bool,
    /// The effect it draws, for an effect's slot.
    pub(crate) effect: Option<EffectPart>,
}

/// What an effect's slot draws: the effect, its pixels per unit, and its shapes' instances in
/// [`Buffer::Effects`], made again each frame.
#[derive(Clone, Debug)]
pub(crate) struct EffectPart {
    pub(crate) call: Arc<sprig_fx::effect::Call>,
    pub(crate) scale: f32,
    pub(crate) instances: Range<u32>,
}

/// Where an effect draws, for [`PassItem::Effect`].
#[derive(Clone, Debug, PartialEq)]
pub struct EffectPlace {
    /// Its instances in [`Buffer::Effects`]: draw six vertices for each.
    pub instances: Range<u32>,
    /// Where its uniforms are in [`Buffer::EffectGlobals`], in bytes: bind them at this dynamic offset.
    pub globals: u64,
    /// The target pixels it may change: x, y, width, height. Set it as the scissor.
    pub scissor: [u32; 4],
}

/// A mask waiting to be copied into the atlas texture: its top-left texel and size, and where its pixels start.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pending {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) at: usize,
}

impl Build {
    /// The current clip's bounds in whole pixels inside the current pass, or `None` when they're empty.
    pub(crate) fn clip_pass_bounds(&self) -> Option<[i32; 4]> {
        let c = self.clip_bounds();
        let parent = self.passes[self.open.last().expect("the root pass is open").0].bounds;
        let b = [
            (c[0].floor().max(i32::MIN as f32) as i32).max(parent[0]),
            (c[1].floor().max(i32::MIN as f32) as i32).max(parent[1]),
            (c[2].ceil().min(i32::MAX as f32) as i32).min(parent[2]),
            (c[3].ceil().min(i32::MAX as f32) as i32).min(parent[3]),
        ];
        (b[2] > b[0] && b[3] > b[1]).then_some(b)
    }

    /// Opens a pass for a mask or what it masks, bounded by `bounds` (or an empty rectangle), and returns it.
    pub(crate) fn open_pass(&mut self, bounds: Option<[i32; 4]>) -> usize {
        let index = self.passes.len();
        let items = self.item_pool.pop().unwrap_or_default();
        self.passes.push(Pass {
            bounds: bounds.unwrap_or([0; 4]),
            items,
            composited: false,
            target: 0,
            offset: [0; 2],
            late: false,
        });
        self.open.push((index, 1.0, [0.0; 4], self.records.len()));
        index
    }

    /// Leaves the record a mask's drawing is in that ends the fades around it, if it's in one.
    pub(crate) fn end_mask_fade(&mut self) {
        let c = &self.clips[self.clip as usize];
        if c.flags & FADES != 0 && c.alpha == 0 {
            self.clip = c.parent;
        }
    }

    /// Ends the innermost mask's drawing, and opens a pass for what it masks, over the same rectangle.
    pub(crate) fn mask_content(&mut self) {
        if self.patch.is_some() || self.open.len() < 2 {
            return;
        }
        let Some(m) = self.masks.last_mut().filter(|m| !m.content) else {
            return;
        };
        m.content = true;
        let bounds = m.drawn;
        self.open.pop();
        self.bounds_through_transforms();
        let pass = self.open_pass(bounds);
        self.passes[pass].composited = bounds.is_some();
    }

    /// Closes what the innermost mask masks, and composites it through the mask.
    pub(crate) fn pop_mask(&mut self) {
        if self.patch.is_some() || self.open.len() < 2 {
            return;
        }
        let Some(m) = self.masks.pop() else { return };
        let (index, ..) = self.open.pop().expect("a pass is open");
        let Some(b) = m.drawn.filter(|_| m.content) else {
            return;
        };
        // The mask's texture and what it masks'.
        self.layer_texels += 2 * texels(b);
        let mask = [b[0] as f32, b[1] as f32, (b[2] - b[0]) as f32, (b[3] - b[1]) as f32];
        // The composite isn't clipped: what it composites was, as it was drawn (as in cpu.rs).
        let saved = self.clip;
        self.clip = 0;
        let instance = self.hot.len() as u32;
        let rect = [b[0] as f32, b[1] as f32, (b[2] - b[0]) as f32, (b[3] - b[1]) as f32];
        self.push(
            Instance {
                kind: MASKED,
                rect,
                aux0: mask,
                param: 1.0,
                flags: u32::from(m.luminance) | u32::from(m.inverted) << 1,
                ..Instance::default()
            },
            [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]],
        );
        self.clip = saved;
        self.composite(PassItem::Masked(index, Some(m.pass), instance), instance);
    }

    /// Draws instance `instance`, which `push` just appended to the current pass's instance run, on its own,
    /// as `item`, with the textures it names bound. Returns whether it was drawn at all.
    pub(crate) fn composite(&mut self, item: PassItem, instance: u32) -> bool {
        let parent = self.open.last().expect("the root pass is open").0;
        let items = &mut self.passes[parent].items;
        match items.last_mut() {
            Some(PassItem::Instances(r)) if r.end == instance + 1 => {
                r.end -= 1;
                if r.start == r.end {
                    items.pop();
                }
            }
            _ => return false,
        }
        items.push(item);
        true
    }

    /// Closes the innermost layer and composites it into its parent.
    pub(crate) fn pop_layer(&mut self) {
        let (index, opacity, drawn, cmd) = self.open.pop().expect("a layer is open");
        if is_empty(drawn) {
            return;
        }
        let parent_bounds = self.passes[self.open.last().expect("the root pass is open").0].bounds;
        // Inside a transform that moves, what it draws can be anywhere in its clips.
        let b = if self.in_motion() {
            match self.clip_pass_bounds() {
                Some(b) => b,
                None => return,
            }
        } else {
            [
                (drawn[0].floor() as i32).max(parent_bounds[0]),
                (drawn[1].floor() as i32).max(parent_bounds[1]),
                (drawn[2].ceil() as i32).min(parent_bounds[2]),
                (drawn[3].ceil() as i32).min(parent_bounds[3]),
            ]
        };
        if b[2] <= b[0] || b[3] <= b[1] {
            return;
        }
        self.passes[index].bounds = b;
        self.passes[index].composited = true;
        self.layer_texels += texels(b);
        // The composite isn't clipped: the layer's contents were, as they were drawn (as in cpu.rs).
        let saved = self.clip;
        self.clip = 0;
        let instance = self.hot.len() as u32;
        let rect = [b[0] as f32, b[1] as f32, (b[2] - b[0]) as f32, (b[3] - b[1]) as f32];
        self.push(
            Instance {
                kind: LAYER,
                rect,
                param: opacity,
                ..Instance::default()
            },
            [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]],
        );
        self.clip = saved;
        if !self.composite(PassItem::Layer(index, instance), instance) {
            return;
        }
        if let Some(r) = self.records.get_mut(cmd) {
            r.first = instance;
            r.count = 1;
        }
    }
}

/// A layer pass's page pixel at its target's top-left corner, and its target's size.
pub(crate) fn frame_of(pass: &Pass, targets: &[(u32, u32)]) -> ((f32, f32), (u32, u32)) {
    let [x0, y0, ..] = pass.bounds;
    let origin = (x0 as f32 - pass.offset[0] as f32, y0 as f32 - pass.offset[1] as f32);
    match pass.target.checked_sub(1).and_then(|t| targets.get(t)) {
        Some(&size) => (origin, size),
        None => (origin, pass.size()),
    }
}

/// Gives every composited pass but the root a texture and a place in it (see [`RenderCore::targets`]): those at
/// one depth share textures, packed a shelf at a time, tallest first, into no more than `max` pixels each way.
/// One with a canvas in it gets a texture of its own, as the host drawing in it may assume, and so does a late one
/// (drawn in the middle of another's drawing, it can't share a texture that's cleared when it's first drawn).
pub(crate) fn place_passes(
    passes: &mut [Pass],
    max: u32,
    depths: &mut Vec<u32>,
    order: &mut Vec<usize>,
    targets: &mut Vec<(u32, u32)>,
) {
    targets.clear();
    depths.clear();
    depths.resize(passes.len(), 0);
    // Each pass is deeper than every pass that reads it (a filter's can be read by two), so it's drawn first.
    order.clear();
    order.push(0);
    while let Some(p) = order.pop() {
        let d = depths[p] + 1;
        for item in &passes[p].items {
            let (c, m) = match *item {
                PassItem::Layer(c, _) => (c, None),
                PassItem::Masked(c, m, _) => (c, m),
                PassItem::Host(_)
                | PassItem::Effect(_)
                | PassItem::Instances(_)
                | PassItem::Image(_, _)
                | PassItem::Backdrop(_) => continue,
            };
            for c in std::iter::once(c).chain(m) {
                if depths[c] < d {
                    depths[c] = d;
                    order.push(c);
                }
            }
        }
    }
    for pass in passes.iter_mut() {
        (pass.target, pass.offset) = (0, [0; 2]);
    }
    order.clear();
    order.extend((1..passes.len()).filter(|&i| passes[i].composited));
    order.sort_unstable_by_key(|&i| (depths[i], std::cmp::Reverse(passes[i].size().1), i));
    let own = |p: &Pass| p.late || p.items.iter().any(|item| matches!(item, PassItem::Host(_)));
    let mut at = 0;
    while at < order.len() {
        let depth = depths[order[at]];
        let end = order[at..]
            .iter()
            .position(|&i| depths[i] != depth)
            .map_or(order.len(), |n| at + n);
        // About square: as wide as the widest, or as the root of their area.
        let (mut widest, mut area) = (0, 0u64);
        for &i in &order[at..end] {
            if !own(&passes[i]) {
                let (w, h) = passes[i].size();
                widest = widest.max(w);
                area += u64::from(w) * u64::from(h);
            }
        }
        let width = ((area as f64).sqrt().ceil() as u32).max(widest).min(max);
        let (mut shared, mut x, mut y, mut shelf) = (0, 0, 0, 0);
        for &i in &order[at..end] {
            let (w, h) = passes[i].size();
            if own(&passes[i]) {
                targets.push((w, h));
                passes[i].target = targets.len();
                continue;
            }
            if x > 0 && x + w > width {
                (x, y, shelf) = (0, y + shelf, 0);
            }
            if shared == 0 || (y > 0 && y + h > max) {
                targets.push((0, 0));
                (shared, x, y, shelf) = (targets.len(), 0, 0, 0);
            }
            (passes[i].target, passes[i].offset) = (shared, [x, y]);
            (x, shelf) = (x + w, shelf.max(h));
            let size = &mut targets[shared - 1];
            *size = (size.0.max(x), size.1.max(y + shelf));
        }
        at = end;
    }
}

/// The whole page pixels a canvas of `shape` may draw, inside `clip` and the pass's `page`, or `None` when
/// that's nothing.
pub(crate) fn host_bounds(shape: &RRect, clip: Bounds, page: [i32; 4]) -> Option<[i32; 4]> {
    let r = shape.rect;
    let v = intersect([r.x, r.y, r.right(), r.bottom()], clip);
    let b = intersect_px(
        [
            v[0].floor() as i32,
            v[1].floor() as i32,
            v[2].ceil() as i32,
            v[3].ceil() as i32,
        ],
        page,
    );
    (b[2] > b[0] && b[3] > b[1]).then_some(b)
}

/// The alpha the fades around clip record `clip` multiply by, as their opacities are (not as their transitions
/// run).
pub(crate) fn static_fade(clips: &[ClipRecord], clip: u32) -> f32 {
    let mut a = 1.0;
    let mut k = clips.get(clip as usize).map_or(0, |c| c.alpha);
    while k != 0 && a > 0.0 {
        let Some(r) = clips.get(k as usize) else {
            break;
        };
        a *= r.rect[0].clamp(0.0, 1.0);
        k = clips.get(r.parent as usize).map_or(0, |c| c.alpha);
    }
    a
}

/// How many pixels whole bounds cover.
pub(crate) fn texels(b: [i32; 4]) -> u64 {
    u64::from((b[2] - b[0]).max(0) as u32) * u64::from((b[3] - b[1]).max(0) as u32)
}

pub(crate) fn intersect_px(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}
