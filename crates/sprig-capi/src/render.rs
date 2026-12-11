//! The render core: a document's draw data, for a backend to upload and draw (see [`records`](crate::records) for
//! the contract).
//!
//! Arrays a core returns (writes, atlas writes, targets, a pass' items) stay valid until the next call that changes
//! it ([`sprig_core_update`], [`sprig_core_clear_writes`], [`sprig_core_set_view`], [`sprig_core_set_time`],
//! [`sprig_core_forget_glyphs`] and the budgets' setters) or the next call of the same function, and the bytes
//! they point to as long.

use sprig::render::{PassItem, RenderCore};
use sprig::{Damage, ListChange, ScaledList};

use crate::document::{SprigDocument, SprigNode, handle_of};
use crate::ffi::{Fail, Handle, SPRIG_ERROR_STATE, SprigStatus, free, guard, handle, put, with, with_status};
use crate::records::{
    SPRIG_GLOBALS_STRIDE, SPRIG_ITEM_BACKDROP, SPRIG_ITEM_EFFECT, SPRIG_ITEM_HOST, SPRIG_ITEM_IMAGE,
    SPRIG_ITEM_INSTANCES, SPRIG_ITEM_LAYER, SPRIG_ITEM_MASKED, SPRIG_NO_PASS, SprigBuffer, SprigPassItem,
    buffer_number, buffer_of,
};

/// The render core: the draw data of a document's frames, kept up to date by [`sprig_core_update`]. It owns no GPU
/// objects; the program's backend copies what it writes and draws its passes. Make one with [`sprig_core_new`],
/// free it with [`sprig_core_free`].
pub struct SprigCore {
    core: RenderCore,
    /// The display list drawn, in device pixels, and the scale it was made at.
    list: ScaledList,
    scale: f32,
    /// The document drawn (0 for none) and how many of its updates were seen.
    doc: u64,
    seen: u64,
    /// The view the program set, if it did: otherwise the document's target, from the page's top left.
    view: Option<((u32, u32), (f32, f32))>,
    /// The target size of the document last drawn, for the view it falls back to.
    target: (u32, u32),
    writes: Vec<SprigBufferWrite>,
    atlas_writes: Vec<SprigAtlasWrite>,
    image_writes: Vec<SprigAtlasWrite>,
    targets: Vec<SprigSize>,
    items: Vec<SprigPassItem>,
    poisoned: bool,
}

impl Handle for SprigCore {
    const NAME: &'static str = "core";

    fn poisoned(&mut self) -> &mut bool {
        &mut self.poisoned
    }
}

/// A size in pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SprigSize {
    pub width: u32,
    pub height: u32,
}

/// Bytes to copy into one of the backend's buffers.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigBufferWrite {
    /// Which buffer: [`SPRIG_BUFFER_INSTANCES`](crate::records::SPRIG_BUFFER_INSTANCES) and the rest.
    pub buffer: SprigBuffer,
    /// Where they go in it, in bytes: a multiple of 4.
    pub offset: u64,
    /// The bytes, `len` of them: a multiple of 4.
    pub data: *const u8,
    pub len: usize,
}

/// Texels to copy into an atlas texture: `width` by `height` of them at (`x`, `y`), rows tightly packed, `len`
/// bytes in all. A mask for the atlas has one byte a texel; an image level for the image atlas four (premultiplied
/// RGBA8, sRGB-encoded).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigAtlasWrite {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: *const u8,
    pub len: usize,
}

/// One drawing pass: the root target's (pass 0), or a layer's, a mask's, what a mask masks, or a rounded canvas'.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigPass {
    /// The page pixels it covers, whole: x0, y0, x1, y1.
    pub bounds: [i32; 4],
    /// Where its rectangle's top-left corner is in its target, in pixels (0, 0 for pass 0).
    pub offset: [u32; 2],
    /// Its rectangle's size in its target: its bounds, at least a pixel each way (pass 0 draws its whole target).
    pub size: [u32; 2],
    /// The page pixel at its target's top-left corner, as its uniforms have it.
    pub frame_origin: [f32; 2],
    /// Its target's size, as its uniforms have it: the viewport to draw it with.
    pub frame_size: [u32; 2],
    /// The target it draws into: 0 for the backend's own, else the layer texture of `sprig_core_targets()[target -
    /// 1]`'s size.
    pub target: u32,
    /// 1 when something draws this pass; 0 for a layer that turned out empty, which has no texture and isn't drawn;
    /// 2 for a backdrop filter's pass, which has a texture but is drawn by its [`SPRIG_ITEM_BACKDROP`] item, not
    /// with its target's other passes.
    pub composited: u32,
    /// How many items it draws ([`sprig_core_pass_items`]).
    pub item_count: u32,
    /// Its uniforms' offset in [`SPRIG_BUFFER_GLOBALS`](crate::records::SPRIG_BUFFER_GLOBALS), in bytes: the
    /// dynamic offset to bind group 0 at.
    pub globals_offset: u32,
}

/// Where the host draws a canvas, for [`SPRIG_ITEM_HOST`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigHostPlace {
    /// The canvas element.
    pub node: SprigNode,
    /// 1 when some of it shows; 0 when none does, and there's nothing to draw.
    pub visible: u32,
    /// The size of the target it's drawn in.
    pub target_size: [u32; 2],
    /// The page pixel at the target's top-left corner.
    pub origin: [f32; 2],
    /// The canvas' border box in the target's pixels: x, y, width, height.
    pub rect: [f32; 4],
    /// Its corner radii, top left, top right, bottom right, bottom left (drawing into a texture of its own when
    /// rounded, which Sprig composites with them).
    pub radii: [f32; 4],
    /// The target pixels it may draw: x, y, width, height. Set it as the scissor.
    pub scissor: [u32; 4],
    /// The target it's drawn in, as its pass's [`SprigPass::target`] has it: 0 for the backend's own, else a layer
    /// texture. A backend whose layers have another format than its own target picks its pipeline by it.
    pub target: u32,
}

/// Where an effect draws, for [`SPRIG_ITEM_EFFECT`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigEffectPlace {
    /// 1 when it draws; 0 when it has nothing to draw.
    pub visible: u32,
    /// Its instances in [`SPRIG_BUFFER_EFFECTS`](crate::records::SPRIG_BUFFER_EFFECTS): draw six vertices for each
    /// from `first` to `end`.
    pub first: u32,
    pub end: u32,
    /// Its uniforms' offset in [`SPRIG_BUFFER_EFFECT_GLOBALS`](crate::records::SPRIG_BUFFER_EFFECT_GLOBALS), in
    /// bytes: the dynamic offset to bind the effect pipeline's group 0 at.
    pub globals_offset: u32,
    /// The target pixels it may change: x, y, width, height. Set it as the scissor.
    pub scissor: [u32; 4],
}

/// What a [`SPRIG_ITEM_BACKDROP`] item copies, and the passes it draws then.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigBackdropCopy {
    /// The rectangle of the item's pass's target texture to copy: x, y, width, height. Empty (width 0) when none
    /// of it is in the target, and nothing is copied.
    pub src: [u32; 4],
    /// The pass to copy into: the copy lands in its texture with its top-left corner at `dst`, in texels.
    pub pass: u32,
    pub dst: [u32; 2],
    /// 1 when the copy covers that pass's whole rectangle; 0 when its texture is to be cleared to transparent
    /// first.
    pub covers: u32,
    /// The passes to draw after the copy, in order, from `first_pass` to one before `end_pass`.
    pub first_pass: u32,
    pub end_pass: u32,
}

/// A color, premultiplied, each channel from 0 to 1.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// The root target's size and the page pixel at its top-left corner.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigView {
    pub width: u32,
    pub height: u32,
    pub x: f32,
    pub y: f32,
}

/// How the atlas is doing (see `sprig_core_set_atlas_budget`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigAtlasStats {
    /// The side of the atlas texture, in texels.
    pub size: u32,
    /// The side its budget lets it grow to.
    pub limit: u32,
    /// Its pages, and those holding masks.
    pub pages: u32,
    pub used_pages: u32,
    /// The masks it holds.
    pub masks: u64,
    /// Pages let go of to make room, ever.
    pub evicted_pages: u64,
    /// Times it was emptied whole, ever.
    pub clears: u64,
}

const _: () = assert!(size_of::<SprigSize>() == 8);
const _: () = assert!(size_of::<SprigPass>() == 64);
const _: () = assert!(size_of::<SprigHostPlace>() == 80);
const _: () = assert!(size_of::<SprigEffectPlace>() == 32);
const _: () = assert!(size_of::<SprigColor>() == 16);
const _: () = assert!(size_of::<SprigView>() == 16);
const _: () = assert!(size_of::<SprigAtlasStats>() == 40);

/// Makes a render core whose textures are at most `max_texture` texels on a side: the GPU's largest 2D texture
/// (8192 is safe nearly everywhere). Returns null on a failure.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_core_new(max_texture: u32) -> *mut SprigCore {
    guard(std::ptr::null_mut(), || {
        let core = SprigCore {
            core: RenderCore::new(max_texture.max(crate::records::SPRIG_ATLAS_PAGE)),
            list: ScaledList::new(),
            scale: 1.0,
            doc: 0,
            seen: 0,
            view: None,
            target: (0, 0),
            writes: Vec::new(),
            atlas_writes: Vec::new(),
            image_writes: Vec::new(),
            targets: Vec::new(),
            items: Vec::new(),
            poisoned: false,
        };
        Ok(Box::into_raw(Box::new(core)))
    })
}

/// Frees a render core. Null does nothing.
///
/// # Safety
///
/// `core` is null or a core from this library that isn't used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_free(core: *mut SprigCore) {
    // SAFETY: the caller promises `core` is null or a core made by `Box::into_raw` and not used again.
    unsafe { free(core) }
}

/// Brings the core up to the document's last update, doing only the work that update's damage needs: nothing for
/// none (but the clock, for running transitions), the changed instances for a paint, what was added for a splice,
/// everything otherwise or when it missed an update, the scale changed, or it's given another document. Then the
/// backend uploads the writes and draws the passes.
///
/// Fails with [`SPRIG_ERROR_STATE`] when the document was never updated.
///
/// # Safety
///
/// `core` and `doc` are null or live, and not used by anything else during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_update(core: *mut SprigCore, doc: *mut SprigDocument) -> SprigStatus {
    // SAFETY: the caller promises both handles are null or live and used by nothing else during the call.
    unsafe {
        with_status(core, |c| {
            let d = handle(doc)?;
            if d.seq == 0 {
                return Err(Fail::new(
                    SPRIG_ERROR_STATE,
                    "the document has no frame yet: call sprig_document_update first",
                ));
            }
            c.target = d.size;
            if c.view.is_none() && c.core.view() != Some((d.size, (0.0, 0.0))) {
                c.core.set_view(d.size, (0.0, 0.0));
            }
            if c.doc != d.id {
                if c.doc != 0 {
                    c.core.forget_glyphs();
                }
                c.list.forget();
            } else if c.seen == d.seq && c.core.is_prepared() {
                return Ok(());
            }
            // A core a budget change emptied builds whole, document changed or not.
            let next = c.doc == d.id && c.seen + 1 == d.seq && c.scale == d.scale && c.core.is_prepared();
            let scale = d.scale;
            let (frame, engine) = d
                .doc
                .current_with_engine()
                .ok_or_else(|| Fail::new(SPRIG_ERROR_STATE, "no frame"))?;
            if !next {
                c.list.forget();
            }
            match c
                .list
                .update(&frame.display_list, d.damage.as_ref().unwrap_or(&Damage::Full), scale)
            {
                ListChange::Time(t) => c.core.set_time(t),
                ListChange::Patch(list, ranges) => {
                    c.core.patch(list, ranges, engine);
                }
                ListChange::Splice(list, edit) => {
                    c.core.splice(list, edit, engine);
                }
                ListChange::Full(list) => c.core.prepare(list, engine),
            }
            c.doc = d.id;
            c.seen = d.seq;
            c.scale = scale;
            Ok(())
        })
    }
}

/// The bytes buffer `buffer` must have room for: make it at least this big before copying the writes (0 for a
/// buffer number past [`SPRIG_BUFFER_COUNT`](crate::records::SPRIG_BUFFER_COUNT), or on a failure).
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_capacity(core: *mut SprigCore, buffer: SprigBuffer) -> u64 {
    // SAFETY: the caller promises `core` is null or live.
    unsafe {
        with(core, 0, |c| {
            let b = buffer_of(buffer).ok_or_else(|| Fail::range(format!("{buffer} isn't a buffer")))?;
            Ok(c.core.capacity(b))
        })
    }
}

/// The buffer writes waiting, in order (a later one may write over an earlier), and their count at `count`.
///
/// # Safety
///
/// `core` is null or a live core; `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_writes(core: *mut SprigCore, count: *mut usize) -> *const SprigBufferWrite {
    // SAFETY: the caller promises `core` is null or live, and `count` null or writable.
    unsafe {
        put(count, 0);
        with(core, std::ptr::null(), |c| {
            let SprigCore { core, writes, .. } = c;
            writes.clear();
            writes.extend(core.writes().map(|w| SprigBufferWrite {
                buffer: buffer_number(w.buffer),
                offset: w.offset,
                data: w.data.as_ptr(),
                len: w.data.len(),
            }));
            put(count, writes.len());
            Ok(writes.as_ptr())
        })
    }
}

/// The side of the atlas texture in texels: R8 unorm, square. Replace the texture when it changes (the new one
/// starts empty; the core sends every mask again).
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_atlas_size(core: *mut SprigCore) -> u32 {
    // SAFETY: the caller promises `core` is null or live.
    unsafe { with(core, 0, |c| Ok(c.core.atlas_size())) }
}

/// The masks waiting to be copied into the atlas texture, in order, and their count at `count`. A mask may be
/// written over another the core let go of; nothing samples past a mask's own texels.
///
/// # Safety
///
/// `core` is null or a live core; `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_atlas_writes(core: *mut SprigCore, count: *mut usize) -> *const SprigAtlasWrite {
    // SAFETY: the caller promises `core` is null or live, and `count` null or writable.
    unsafe {
        put(count, 0);
        with(core, std::ptr::null(), |c| {
            let SprigCore { core, atlas_writes, .. } = c;
            atlas_writes.clear();
            atlas_writes.extend(core.atlas_writes().map(|w| SprigAtlasWrite {
                x: w.x,
                y: w.y,
                width: w.width,
                height: w.height,
                pixels: w.pixels.as_ptr(),
                len: w.pixels.len(),
            }));
            put(count, atlas_writes.len());
            Ok(atlas_writes.as_ptr())
        })
    }
}

/// The side of the image atlas texture, in texels: RGBA8 unorm (not sRGB), square. A backend makes it once
/// [`sprig_core_image_writes`] has any (until then a 1 by 1 texture will do at
/// [`SPRIG_BINDING_IMAGES`](crate::records::SPRIG_BINDING_IMAGES)), and makes it again when this changes (the new
/// one starts empty; the core sends every image again).
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_image_atlas_size(core: *mut SprigCore) -> u32 {
    // SAFETY: the caller promises `core` is null or live.
    unsafe { with(core, 0, |c| Ok(c.core.image_atlas_size())) }
}

/// The image levels waiting to be copied into the image atlas texture, in order, four bytes a texel, and their
/// count at `count`. Each points into the image itself, good until the next call that changes the core.
///
/// # Safety
///
/// `core` is null or a live core; `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_image_writes(core: *mut SprigCore, count: *mut usize) -> *const SprigAtlasWrite {
    // SAFETY: the caller promises `core` is null or live, and `count` null or writable.
    unsafe {
        put(count, 0);
        with(core, std::ptr::null(), |c| {
            let SprigCore { core, image_writes, .. } = c;
            image_writes.clear();
            image_writes.extend(core.image_writes().map(|w| SprigAtlasWrite {
                x: w.x,
                y: w.y,
                width: w.width,
                height: w.height,
                pixels: w.pixels.as_ptr(),
                len: w.pixels.len(),
            }));
            put(count, image_writes.len());
            Ok(image_writes.as_ptr())
        })
    }
}

/// Forgets the writes waiting, once the backend copied them.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_clear_writes(core: *mut SprigCore) -> SprigStatus {
    // SAFETY: the caller promises `core` is null or live.
    unsafe {
        with_status(core, |c| {
            c.core.clear_writes();
            Ok(())
        })
    }
}

/// Whether there's something to draw: a document was drawn.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_is_prepared(core: *mut SprigCore) -> bool {
    // SAFETY: the caller promises `core` is null or live.
    unsafe { with(core, false, |c| Ok(c.core.is_prepared())) }
}

/// The sizes of the textures the layer passes draw into, and their count at `count`: a pass whose `target` is `t`
/// draws into a texture of `targets[t - 1]`'s size. Draw them from the last to the first, then the backend's own
/// target, so every layer is finished before the pass that composites it.
///
/// # Safety
///
/// `core` is null or a live core; `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_targets(core: *mut SprigCore, count: *mut usize) -> *const SprigSize {
    // SAFETY: the caller promises `core` is null or live, and `count` null or writable.
    unsafe {
        put(count, 0);
        with(core, std::ptr::null(), |c| {
            let SprigCore { core, targets, .. } = c;
            targets.clear();
            targets.extend(
                core.targets()
                    .iter()
                    .map(|&(width, height)| SprigSize { width, height }),
            );
            put(count, targets.len());
            Ok(targets.as_ptr())
        })
    }
}

/// How many passes there are. Pass 0 draws into the backend's own target.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_pass_count(core: *mut SprigCore) -> u32 {
    // SAFETY: the caller promises `core` is null or live.
    unsafe { with(core, 0, |c| Ok(c.core.passes().len() as u32)) }
}

/// The pass checked to be in range.
fn pass_index(c: &SprigCore, pass: u32) -> Result<usize, Fail> {
    let i = pass as usize;
    if i < c.core.passes().len() {
        Ok(i)
    } else {
        Err(Fail::range(format!(
            "pass {pass} is past the last of {}",
            c.core.passes().len()
        )))
    }
}

/// Writes pass `pass` to `out`.
///
/// # Safety
///
/// `core` is null or a live core; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_pass(core: *mut SprigCore, pass: u32, out: *mut SprigPass) -> SprigStatus {
    // SAFETY: the caller promises `core` is null or live, and `out` null or writable.
    unsafe {
        with_status(core, |c| {
            let i = pass_index(c, pass)?;
            let p = &c.core.passes()[i];
            let (origin, frame) = c.core.pass_frame(i);
            let size = if i == 0 { frame } else { p.size() };
            put(
                out,
                SprigPass {
                    bounds: p.bounds,
                    offset: if i == 0 { [0, 0] } else { p.offset },
                    size: [size.0, size.1],
                    frame_origin: [origin.0, origin.1],
                    frame_size: [frame.0, frame.1],
                    target: if i == 0 { 0 } else { p.target as u32 },
                    composited: if i > 0 && p.late {
                        2
                    } else {
                        u32::from(i == 0 || p.composited)
                    },
                    item_count: p.items.len() as u32,
                    globals_offset: pass * SPRIG_GLOBALS_STRIDE,
                },
            );
            Ok(())
        })
    }
}

/// Pass `pass`'s items, in the order they're drawn, and their count at `count`.
///
/// # Safety
///
/// `core` is null or a live core; `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_pass_items(
    core: *mut SprigCore,
    pass: u32,
    count: *mut usize,
) -> *const SprigPassItem {
    // SAFETY: the caller promises `core` is null or live, and `count` null or writable.
    unsafe {
        put(count, 0);
        with(core, std::ptr::null(), |c| {
            let i = pass_index(c, pass)?;
            let SprigCore { core, items, .. } = c;
            items.clear();
            items.extend(core.passes()[i].items.iter().map(|item| {
                let none = SprigPassItem {
                    pass: SPRIG_NO_PASS,
                    mask_pass: SPRIG_NO_PASS,
                    ..SprigPassItem::default()
                };
                match *item {
                    PassItem::Image(ref image, instance) => SprigPassItem {
                        kind: SPRIG_ITEM_IMAGE,
                        first: instance,
                        end: instance + 1,
                        texture: image.texture_key().expect("external texture"),
                        ..none
                    },
                    PassItem::Instances(ref r) => SprigPassItem {
                        kind: SPRIG_ITEM_INSTANCES,
                        first: r.start,
                        end: r.end,
                        ..none
                    },
                    PassItem::Layer(child, instance) => SprigPassItem {
                        kind: SPRIG_ITEM_LAYER,
                        pass: child as u32,
                        first: instance,
                        end: instance + 1,
                        ..none
                    },
                    PassItem::Masked(content, mask, instance) => SprigPassItem {
                        kind: SPRIG_ITEM_MASKED,
                        pass: content as u32,
                        mask_pass: mask.map_or(SPRIG_NO_PASS, |m| m as u32),
                        first: instance,
                        end: instance + 1,
                        ..none
                    },
                    PassItem::Host(h) => SprigPassItem {
                        kind: SPRIG_ITEM_HOST,
                        index: h as u32,
                        ..none
                    },
                    PassItem::Effect(e) => SprigPassItem {
                        kind: SPRIG_ITEM_EFFECT,
                        index: e as u32,
                        ..none
                    },
                    PassItem::Backdrop(k) => SprigPassItem {
                        kind: SPRIG_ITEM_BACKDROP,
                        pass: core.backdrop_passes(k).start.saturating_sub(1) as u32,
                        index: k as u32,
                        ..none
                    },
                }
            }));
            put(count, items.len());
            Ok(items.as_ptr())
        })
    }
}

/// Writes where the host draws canvas `host` of pass `pass` (a [`SPRIG_ITEM_HOST`] item's `index`) to `out`.
///
/// # Safety
///
/// `core` is null or a live core; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_host_place(
    core: *mut SprigCore,
    pass: u32,
    host: u32,
    out: *mut SprigHostPlace,
) -> SprigStatus {
    // SAFETY: the caller promises the handles are null or live, and `out` null or writable.
    unsafe {
        with_status(core, |c| {
            let i = pass_index(c, pass)?;
            if !c.core.passes()[i].items.contains(&PassItem::Host(host as usize)) {
                return Err(Fail::range(format!("pass {pass} has no canvas {host}")));
            }
            let place = match c.core.host_place(i, host as usize) {
                Some(p) => SprigHostPlace {
                    node: handle_of(p.node),
                    visible: 1,
                    target_size: [p.target_size.0, p.target_size.1],
                    origin: [p.origin.0, p.origin.1],
                    rect: p.rect,
                    radii: p.radii,
                    scissor: p.scissor,
                    target: if i == 0 { 0 } else { c.core.passes()[i].target as u32 },
                },
                None => SprigHostPlace::default(),
            };
            put(out, place);
            Ok(())
        })
    }
}

/// Writes where effect `effect` of pass `pass` (a [`SPRIG_ITEM_EFFECT`] item's `index`) draws to `out`.
///
/// # Safety
///
/// `core` is null or a live core; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_effect_place(
    core: *mut SprigCore,
    pass: u32,
    effect: u32,
    out: *mut SprigEffectPlace,
) -> SprigStatus {
    // SAFETY: the caller promises `core` is null or live, and `out` null or writable.
    unsafe {
        with_status(core, |c| {
            let i = pass_index(c, pass)?;
            if !c.core.passes()[i].items.contains(&PassItem::Effect(effect as usize)) {
                return Err(Fail::range(format!("pass {pass} has no effect {effect}")));
            }
            let place = match c.core.effect_place(i, effect as usize) {
                Some(p) => SprigEffectPlace {
                    visible: 1,
                    first: p.instances.start,
                    end: p.instances.end,
                    globals_offset: p.globals as u32,
                    scissor: p.scissor,
                },
                None => SprigEffectPlace::default(),
            };
            put(out, place);
            Ok(())
        })
    }
}

/// Writes what backdrop `backdrop` of pass `pass` (a [`SPRIG_ITEM_BACKDROP`] item's `index`) copies, and the
/// passes it draws then, to `out`.
///
/// # Safety
///
/// `core` is null or a live core; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_backdrop_copy(
    core: *mut SprigCore,
    pass: u32,
    backdrop: u32,
    out: *mut SprigBackdropCopy,
) -> SprigStatus {
    // SAFETY: the caller promises `core` is null or live, and `out` null or writable.
    unsafe {
        with_status(core, |c| {
            let i = pass_index(c, pass)?;
            let k = backdrop as usize;
            if !c.core.passes()[i].items.contains(&PassItem::Backdrop(k)) {
                return Err(Fail::range(format!("pass {pass} has no backdrop {backdrop}")));
            }
            let passes = c.core.backdrop_passes(k);
            let into = passes.start.saturating_sub(1);
            let p = &c.core.passes()[into];
            let (offset, (w, h)) = (p.offset, p.size());
            let copy = c.core.backdrop_copy(i, k);
            let ([x, y, cw, ch], [dx, dy]) = copy.map_or(([0; 4], [0; 2]), |b| (b.src, b.dst));
            put(
                out,
                SprigBackdropCopy {
                    src: [x, y, cw, ch],
                    pass: into as u32,
                    dst: [dx, dy],
                    covers: u32::from(
                        cw > 0
                            && dx <= offset[0]
                            && dy <= offset[1]
                            && dx + cw >= offset[0] + w
                            && dy + ch >= offset[1] + h,
                    ),
                    first_pass: passes.start as u32,
                    end_pass: passes.end as u32,
                },
            );
            Ok(())
        })
    }
}

/// The page's canvas color, premultiplied: its root's background, or its body's, or else transparent. It's drawn
/// as pass 0's first instance, over what the backend's own target held, so a backend needn't clear to it.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_canvas(core: *mut SprigCore) -> SprigColor {
    // SAFETY: the caller promises `core` is null or live.
    unsafe {
        with(core, SprigColor::default(), |c| {
            let k = c.core.canvas();
            Ok(SprigColor {
                r: k.r * k.a,
                g: k.g * k.a,
                b: k.b * k.a,
                a: k.a,
            })
        })
    }
}

/// Sets the backend's own target's size and the page pixel at its top-left corner: to scroll the page, or draw a
/// part of it. It's one small write. A `width` or `height` of 0 goes back to what the core does by itself: the
/// document's target size, from the page's top left.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_set_view(
    core: *mut SprigCore,
    width: u32,
    height: u32,
    x: f32,
    y: f32,
) -> SprigStatus {
    // SAFETY: the caller promises `core` is null or live.
    unsafe {
        with_status(core, |c| {
            if width == 0 || height == 0 {
                c.view = None;
                if c.target != (0, 0) {
                    c.core.set_view(c.target, (0.0, 0.0));
                }
                return Ok(());
            }
            c.view = Some(((width, height), (x, y)));
            c.core.set_view((width, height), (x, y));
            Ok(())
        })
    }
}

/// The backend's own target's size and the page pixel at its top-left corner, as the core draws them (all 0
/// before the first update).
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_view(core: *mut SprigCore) -> SprigView {
    // SAFETY: the caller promises `core` is null or live.
    unsafe {
        with(core, SprigView::default(), |c| {
            Ok(c.core
                .view()
                .map_or(SprigView::default(), |((width, height), (x, y))| SprigView {
                    width,
                    height,
                    x,
                    y,
                }))
        })
    }
}

/// Sets the time transitions are drawn at, in seconds on the document's clock: a write of four bytes.
/// [`sprig_core_update`] does this by itself; it's for a host that draws a frame without updating the document.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_set_time(core: *mut SprigCore, seconds: f64) -> SprigStatus {
    // SAFETY: the caller promises `core` is null or live.
    unsafe {
        with_status(core, |c| {
            c.core.set_time(seconds);
            Ok(())
        })
    }
}

/// Caps the bytes the atlas may take, [`SPRIG_ATLAS_BUDGET`](crate::records::SPRIG_ATLAS_BUDGET) to begin with:
/// past it, the pages of masks a frame doesn't draw are let go of, least recently used first.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_set_atlas_budget(core: *mut SprigCore, bytes: u64) -> SprigStatus {
    // SAFETY: the caller promises `core` is null or live.
    unsafe {
        with_status(core, |c| {
            c.core.set_atlas_budget(bytes);
            Ok(())
        })
    }
}

/// Caps the bytes the image atlas may take, four a texel,
/// [`SPRIG_IMAGE_ATLAS_BUDGET`](crate::records::SPRIG_IMAGE_ATLAS_BUDGET) to begin with: past it, the pages of
/// images a frame doesn't draw are let go of, least recently used first, and an image bigger than the whole atlas
/// draws from a smaller mip level.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_set_image_atlas_budget(core: *mut SprigCore, bytes: u64) -> SprigStatus {
    // SAFETY: the caller promises `core` is null or live.
    unsafe {
        with_status(core, |c| {
            c.core.set_image_atlas_budget(bytes);
            Ok(())
        })
    }
}

/// Caps the texels a frame's layers may have, [`SPRIG_LAYER_BUDGET`](crate::records::SPRIG_LAYER_BUDGET) to begin
/// with: a layer opened past it fades each thing it draws on its own. It takes effect from the next full build.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_set_layer_budget(core: *mut SprigCore, texels: u64) -> SprigStatus {
    // SAFETY: the caller promises `core` is null or live.
    unsafe {
        with_status(core, |c| {
            c.core.set_layer_budget(texels);
            Ok(())
        })
    }
}

/// How the atlas is doing.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_atlas_stats(core: *mut SprigCore) -> SprigAtlasStats {
    // SAFETY: the caller promises `core` is null or live.
    unsafe { with(core, SprigAtlasStats::default(), |c| Ok(stats(c.core.atlas_stats()))) }
}

/// How the image atlas is doing: its `masks` count image levels.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_image_atlas_stats(core: *mut SprigCore) -> SprigAtlasStats {
    // SAFETY: the caller promises `core` is null or live.
    unsafe {
        with(core, SprigAtlasStats::default(), |c| {
            Ok(stats(c.core.image_atlas_stats()))
        })
    }
}

fn stats(s: sprig::render::AtlasStats) -> SprigAtlasStats {
    SprigAtlasStats {
        size: s.size,
        limit: s.limit,
        pages: s.pages,
        used_pages: s.used_pages,
        masks: s.masks as u64,
        evicted_pages: s.evicted_pages,
        clears: s.clears,
    }
}

/// Forgets the glyphs and paths the atlas holds, for a page whose fonts changed. A core given another document
/// does this by itself.
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_forget_glyphs(core: *mut SprigCore) -> SprigStatus {
    // SAFETY: the caller promises `core` is null or live.
    unsafe {
        with_status(core, |c| {
            c.core.forget_glyphs();
            c.list.forget();
            c.seen = 0;
            Ok(())
        })
    }
}

/// Bytes the last update wrote to buffers (not counting the atlas).
///
/// # Safety
///
/// `core` is null or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_core_uploaded(core: *mut SprigCore) -> u64 {
    // SAFETY: the caller promises `core` is null or live.
    unsafe { with(core, 0, |c| Ok(c.core.uploaded())) }
}
