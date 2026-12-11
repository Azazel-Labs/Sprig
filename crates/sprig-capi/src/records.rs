//! The backend's contract: what the buffers hold, what the shader reads from them, and the numbers it reads.
//!
//! A backend owns nine buffers ([`SPRIG_BUFFER_INSTANCES`] to [`SPRIG_BUFFER_EFFECT_GLOBALS`]), an atlas texture,
//! an image atlas texture and the layer passes' textures. After each `sprig_core_update` (and `sprig_core_set_view`, `sprig_core_set_time`)
//! it:
//!
//! 1. makes each buffer at least `sprig_core_capacity` bytes, replacing a smaller one (its contents are written
//!    whole after any growth, so the new one can start empty), and the atlas texture `sprig_core_atlas_size`
//!    texels square, R8 unorm (one replaced starts empty, and the core sends every mask again), and, once
//!    `sprig_core_image_writes` has any, the image atlas texture `sprig_core_image_atlas_size` texels square, RGBA8
//!    unorm (likewise);
//! 2. copies `sprig_core_atlas_writes` (rows of `width` bytes, tightly packed), `sprig_core_image_writes` (rows of
//!    `width * 4` bytes) and `sprig_core_writes` in order (a later write may cover an earlier one), then calls
//!    `sprig_core_clear_writes`;
//! 3. makes a texture of each of `sprig_core_targets`' sizes for the layer passes to draw into, in the target
//!    format, after any update that rebuilt the passes (it may simply do so whenever the sizes change);
//! 4. draws the targets from the last to the first, then its own target (target 0): each is one render pass,
//!    begun at its start even when all it holds is a host canvas, with the viewport the target's size from its
//!    top-left corner. A layer target is cleared to transparent (a backend that opens a target at its first draw
//!    must still clear it). Target 0 is loaded, so the page draws over what the engine drew there, or cleared to a
//!    backdrop of the host's own (white, as a browser's) when nothing is: the page's canvas color, when it has
//!    one, is pass 0's first instance, not a clear. In each, it draws the passes whose `target` it is (but not
//!    those whose `composited` is 2: a backdrop item draws those),
//!    from the last pass to the first (pass 0 is target 0's only pass), each with its globals at
//!    `globals_offset`, and, for layer targets, the scissor its rectangle (`offset`, `size`). A pass draws its
//!    items in order:
//!
//!    - [`SPRIG_ITEM_INSTANCES`]: instances `first` to `end` of the paint pipeline, with a 1 by 1 texture as
//!      both the layer and the mask texture;
//!    - [`SPRIG_ITEM_IMAGE`]: instances `first` to `end`, with the host texture named by `texture` as the image
//!      source. Restore the image atlas afterwards. It uses the same paint shader and premultiplied blending;
//!    - [`SPRIG_ITEM_LAYER`]: instance `first` alone, with pass `pass`'s target texture as the layer texture
//!      (skipped when that pass has no texture: it isn't composited);
//!    - [`SPRIG_ITEM_MASKED`]: instance `first` alone, with pass `pass`'s target texture as the layer texture and
//!      pass `mask_pass`'s as the mask texture (a 1 by 1 transparent texture when it's [`SPRIG_NO_PASS`] or
//!      wasn't composited);
//!    - [`SPRIG_ITEM_HOST`]: the host's own drawing for canvas `index`, placed by `sprig_core_host_place`: the
//!      render pass is ended for it and begun again after, keeping what's drawn (load, not clear);
//!    - [`SPRIG_ITEM_EFFECT`]: effect `index`'s shapes with the effect pipeline (below), placed
//!      by `sprig_core_effect_place`, then back to the paint pipeline and the pass's bindings and scissor;
//!    - [`SPRIG_ITEM_BACKDROP`]: a backdrop filter, over all that's drawn in the target by then (the engine's
//!      drawing too). The render pass is ended (begun first if it wasn't, so a target that clears is cleared);
//!      the rectangle `sprig_core_backdrop_copy` gives for backdrop `index` is copied from this pass's target
//!      texture into pass `pass`'s texture (cleared to transparent first, unless the copy covers its rectangle);
//!      then passes `first_pass` to `end_pass` are drawn in order, each as a layer target is, a render pass of
//!      its own into its own texture; and the render pass is begun again, keeping what's drawn. A target that
//!      can't be copied from leaves the copy transparent: the glass shows nothing under it.
//!
//! The paint pipeline draws four vertices per instance, as a triangle strip, blended with premultiplied alpha (src
//! factor one, dst factor one minus src alpha, for color and alpha) into a non-sRGB RGBA target: Sprig blends in
//! sRGB, as browsers do, so the hardware mustn't convert. No depth or stencil. Its shader is math that reads
//! records through accessors ([`shaders`](crate::shaders)), and what each one reads is the contract:
//!
//! - the vertex math's `Instance`: `rect` and `head` from record `instance` of [`SPRIG_BUFFER_INSTANCES`]
//!   ([`SprigInstance`], [`SPRIG_INSTANCE_STRIDE`] bytes each), and `color` from [`SPRIG_BUFFER_COLORS`]
//!   ([`SPRIG_COLOR_STRIDE`] bytes each), with the vertex's number, 0 to 3;
//! - `sprig_globals()`: the pass's [`SprigGlobals`], [`SPRIG_GLOBALS_SIZE`] bytes at its `globals_offset` in
//!   [`SPRIG_BUFFER_GLOBALS`];
//! - `sprig_clip(i)`, `sprig_stop(i)`, `sprig_xform(i)` and `sprig_cold(i)`: record `i` of [`SPRIG_BUFFER_CLIPS`],
//!   [`SPRIG_BUFFER_STOPS`], [`SPRIG_BUFFER_XFORMS`] and [`SPRIG_BUFFER_COLDS`] ([`SprigClip`], [`SprigStop`],
//!   [`SprigXform`], [`SprigCold`]; the transition records that follow the colds are read as colds);
//! - `sprig_atlas(p)`: texel `p`'s red in the atlas; `sprig_image(p)`: texel `p` of the image atlas (a 1 by 1
//!   texture before there's one);
//! - `sprig_layer(p)` and `sprig_mask_layer(p)`: texel `p` of the item's layer and mask textures (above).
//!
//! Every texel is read whole, at an integer position inside its texture: no sampler, no filtering.
//!
//! The wgpu renderer binds them this way, and so do the WGSL shader's entry points and the HLSL bindings (a
//! register's number is the binding and its space the group):
//!
//! - Vertex buffer 0 is [`SPRIG_BUFFER_INSTANCES`], stepped per instance: a `float32x4` at location
//!   [`SPRIG_LOCATION_RECT`] (offset 0) and a `uint32x4` at [`SPRIG_LOCATION_HEAD`] (offset 16). Vertex buffer 1
//!   is [`SPRIG_BUFFER_COLORS`], stepped per instance: a `uint32` at [`SPRIG_LOCATION_COLOR`]. In HLSL the
//!   locations are semantics `LOC0` to `LOC2`.
//! - Group [`SPRIG_GROUP_PAINT`]: [`SPRIG_BINDING_GLOBALS`] is [`SPRIG_BUFFER_GLOBALS`], a uniform buffer bound
//!   [`SPRIG_GLOBALS_SIZE`] bytes at a time at a dynamic offset; [`SPRIG_BINDING_CLIPS`],
//!   [`SPRIG_BINDING_STOPS`], [`SPRIG_BINDING_XFORMS`] and [`SPRIG_BINDING_COLDS`] are read-only storage buffers;
//!   [`SPRIG_BINDING_ATLAS`] is the atlas and [`SPRIG_BINDING_IMAGES`] the image atlas, 2D float textures.
//! - Group [`SPRIG_GROUP_LAYER`]: [`SPRIG_BINDING_LAYER`] and [`SPRIG_BINDING_MASK_LAYER`], 2D float textures.
//!
//! The effect pipeline draws six vertices per instance, as a triangle list, blended as the paint pipeline is. Its
//! `Inst` is record `instance` of [`SPRIG_BUFFER_EFFECTS`] ([`SprigFxInstance`], [`SPRIG_FX_INSTANCE_STRIDE`]
//! bytes each), and `sprig_fx_globals()` is the effect's [`SprigFxGlobals`], [`SPRIG_FX_GLOBALS_SIZE`] bytes at
//! its offset in [`SPRIG_BUFFER_EFFECT_GLOBALS`]. With wgpu's binding: vertex buffer 0, stepped per instance, a
//! `uint32x4` at location 0 and four `float32x4` at locations 1 to 4; group 0's binding
//! [`SPRIG_FX_BINDING_GLOBALS`] a uniform buffer at a dynamic offset.
//!
//! Both vertex shaders give clip space with +y up, as Direct3D, Metal and wgpu take it; Vulkan's has +y down, so a
//! Vulkan backend negates y in its entry point (the HLSL bindings do when `SPRIG_CLIP_Y_DOWN` is defined) or
//! flips its viewport. A backend that draws on the CPU, as `examples/c/main.c` does, reads the records below.
//!
//! The records' sizes are asserted in Rust and in the header; colors are straight-alpha RGBA8 packed in a
//! `uint32_t`, red in the low byte. Positions are in device pixels: CSS pixels times the scale, with page pixel
//! (0, 0) at the page's top-left corner.

/// A buffer's number.
pub type SprigBuffer = u32;

/// The instances, [`SprigInstance`]s: vertex buffer 0 of the paint pipeline.
pub const SPRIG_BUFFER_INSTANCES: SprigBuffer = 0;
/// Each instance's color: vertex buffer 1 of the paint pipeline.
pub const SPRIG_BUFFER_COLORS: SprigBuffer = 1;
/// The rest of each instance that isn't a bare glyph ([`SprigCold`]), then the transitions' records
/// ([`SprigTrack`]): a storage buffer.
pub const SPRIG_BUFFER_COLDS: SprigBuffer = 2;
/// Clip and fade records ([`SprigClip`]): a storage buffer.
pub const SPRIG_BUFFER_CLIPS: SprigBuffer = 3;
/// Gradient stops ([`SprigStop`]): a storage buffer.
pub const SPRIG_BUFFER_STOPS: SprigBuffer = 4;
/// Transform records ([`SprigXform`]): a storage buffer.
pub const SPRIG_BUFFER_XFORMS: SprigBuffer = 5;
/// Each pass's uniforms ([`SprigGlobals`]), [`SPRIG_GLOBALS_STRIDE`] bytes apart: a uniform buffer.
pub const SPRIG_BUFFER_GLOBALS: SprigBuffer = 6;
/// The effects' shapes ([`SprigFxInstance`]): vertex buffer 0 of the effect pipeline.
pub const SPRIG_BUFFER_EFFECTS: SprigBuffer = 7;
/// Each effect draw's uniforms ([`SprigFxGlobals`]), [`SPRIG_GLOBALS_STRIDE`] bytes apart: a uniform buffer.
pub const SPRIG_BUFFER_EFFECT_GLOBALS: SprigBuffer = 8;
/// How many buffers there are.
pub const SPRIG_BUFFER_COUNT: u32 = 9;

/// The bytes of one [`SprigInstance`] in [`SPRIG_BUFFER_INSTANCES`].
pub const SPRIG_INSTANCE_STRIDE: u32 = 32;
/// The bytes of one color in [`SPRIG_BUFFER_COLORS`].
pub const SPRIG_COLOR_STRIDE: u32 = 4;
/// The bytes of one [`SprigCold`] or [`SprigTrack`] in [`SPRIG_BUFFER_COLDS`].
pub const SPRIG_COLD_STRIDE: u32 = 64;
/// The bytes of one [`SprigClip`] in [`SPRIG_BUFFER_CLIPS`].
pub const SPRIG_CLIP_STRIDE: u32 = 64;
/// The bytes of one [`SprigStop`] in [`SPRIG_BUFFER_STOPS`].
pub const SPRIG_STOP_STRIDE: u32 = 8;
/// The bytes of one [`SprigXform`] in [`SPRIG_BUFFER_XFORMS`].
pub const SPRIG_XFORM_STRIDE: u32 = 64;
/// The bytes of one pass's uniforms ([`SprigGlobals`]), as bound.
pub const SPRIG_GLOBALS_SIZE: u32 = 32;
/// How far apart the passes' uniforms are in [`SPRIG_BUFFER_GLOBALS`], and the effect draws' in
/// [`SPRIG_BUFFER_EFFECT_GLOBALS`], in bytes: the uniform offset alignment every GPU API allows.
pub const SPRIG_GLOBALS_STRIDE: u32 = 256;
/// The bytes of one [`SprigFxInstance`] in [`SPRIG_BUFFER_EFFECTS`].
pub const SPRIG_FX_INSTANCE_STRIDE: u32 = 80;
/// The bytes of one effect draw's uniforms ([`SprigFxGlobals`]), as bound.
pub const SPRIG_FX_GLOBALS_SIZE: u32 = 32;
/// Vertices drawn per instance by the paint pipeline, a triangle strip.
pub const SPRIG_VERTICES_PER_INSTANCE: u32 = 4;
/// Vertices drawn per instance by the effect pipeline, a triangle list.
pub const SPRIG_FX_VERTICES_PER_INSTANCE: u32 = 6;

/// The bytes the atlas may take to begin with (see `sprig_core_set_atlas_budget`): 16 MiB, a texture 4096 texels
/// square.
pub const SPRIG_ATLAS_BUDGET: u64 = 1 << 24;
/// The bytes the image atlas may take to begin with (see `sprig_core_set_image_atlas_budget`): 64 MiB, a texture
/// 4096 texels square.
pub const SPRIG_IMAGE_ATLAS_BUDGET: u64 = 1 << 26;
/// The texels a frame's layers may have to begin with (see `sprig_core_set_layer_budget`).
pub const SPRIG_LAYER_BUDGET: u64 = 1 << 25;
/// The side of an atlas page in texels: the atlas grows, and lets masks go, a page at a time.
pub const SPRIG_ATLAS_PAGE: u32 = 256;

/// The paint shader's bind group of buffers and the atlas.
pub const SPRIG_GROUP_PAINT: u32 = 0;
/// The paint shader's bind group of the textures a composite reads.
pub const SPRIG_GROUP_LAYER: u32 = 1;
/// [`SPRIG_BUFFER_GLOBALS`]' binding: a uniform buffer with a dynamic offset.
pub const SPRIG_BINDING_GLOBALS: u32 = 0;
/// [`SPRIG_BUFFER_CLIPS`]' binding: a read-only storage buffer.
pub const SPRIG_BINDING_CLIPS: u32 = 1;
/// [`SPRIG_BUFFER_STOPS`]' binding: a read-only storage buffer.
pub const SPRIG_BINDING_STOPS: u32 = 2;
/// The atlas' binding: a 2D float texture (R8 unorm), read with `textureLoad`.
pub const SPRIG_BINDING_ATLAS: u32 = 3;
/// [`SPRIG_BUFFER_XFORMS`]' binding: a read-only storage buffer.
pub const SPRIG_BINDING_XFORMS: u32 = 4;
/// [`SPRIG_BUFFER_COLDS`]' binding: a read-only storage buffer.
pub const SPRIG_BINDING_COLDS: u32 = 5;
/// The image atlas' binding: a 2D float texture (RGBA8 unorm), read with `textureLoad`.
pub const SPRIG_BINDING_IMAGES: u32 = 6;
/// In [`SPRIG_GROUP_LAYER`]: the texture a composite draws (a layer's, what a mask masks, a rounded canvas').
pub const SPRIG_BINDING_LAYER: u32 = 0;
/// In [`SPRIG_GROUP_LAYER`]: the mask's texture, for [`SPRIG_ITEM_MASKED`].
pub const SPRIG_BINDING_MASK_LAYER: u32 = 1;
/// The effect shader's binding of [`SPRIG_BUFFER_EFFECT_GLOBALS`], in group 0: a uniform buffer with a dynamic
/// offset.
pub const SPRIG_FX_BINDING_GLOBALS: u32 = 0;
/// The vertex location of [`SprigInstance::rect`], a `float32x4` at offset 0.
pub const SPRIG_LOCATION_RECT: u32 = 0;
/// The vertex location of [`SprigInstance::kind`] to [`SprigInstance::more`], a `uint32x4` at offset 16.
pub const SPRIG_LOCATION_HEAD: u32 = 1;
/// The vertex location of an instance's color, a `uint32` from vertex buffer 1.
pub const SPRIG_LOCATION_COLOR: u32 = 2;

/// A rectangle, rounded by [`SprigCold::radii`], filled with the instance's color.
pub const SPRIG_KIND_FILL: u32 = 0;
/// A rounded rectangle filled with a linear gradient: [`SprigCold::aux0`] is its start (x, y) and end (z, w).
pub const SPRIG_KIND_LINEAR: u32 = 1;
/// A rounded rectangle filled with a radial gradient: [`SprigCold::aux0`] is its center (x, y) and radii (z, w).
pub const SPRIG_KIND_RADIAL: u32 = 2;
/// A rounded rectangle's border: [`SprigCold::aux0`] is its widths (top, right, bottom, left).
pub const SPRIG_KIND_BORDER: u32 = 3;
/// A box shadow outside a rounded rectangle.
pub const SPRIG_KIND_SHADOW: u32 = 4;
/// An inset box shadow.
pub const SPRIG_KIND_INSET: u32 = 5;
/// A glyph or path mask from the atlas, with a cold record (it has a transform's filtering or a gradient).
pub const SPRIG_KIND_GLYPH: u32 = 6;
/// A layer's composite: its texture, faded by [`SprigCold::param`], and with [`SPRIG_LAYER_MATRIX`] in
/// [`SprigCold::flags`] run through the color matrix in cold record [`SprigCold::stops`].
pub const SPRIG_KIND_LAYER: u32 = 7;
/// A canvas the host drew into a texture of its own, composited with its rounded shape.
pub const SPRIG_KIND_HOST: u32 = 8;
/// What a mask masks, composited through the mask.
pub const SPRIG_KIND_MASKED: u32 = 9;
/// A rounded rectangle filled with a conic gradient: [`SprigCold::aux0`] is its center (x, y) and start angle (z,
/// radians clockwise from up).
pub const SPRIG_KIND_CONIC: u32 = 10;
/// A rounded rectangle filled with an image level from the image atlas. [`SprigCold::aux0`] is the image's tile:
/// its origin (x, y) and texels per pixel (z, w); [`SprigCold::aux1`] is the level's top-left texel in the image
/// atlas (u in the low 16 bits, v in the high), its size (width low, height high), and its flags
/// ([`SPRIG_IMAGE_NEAREST`] and the rest). A texel is `floor((p - origin) * texels)` for the nearest, or
/// bilinear between the four around `(p - origin) * texels - 0.5`; clamped to the level, or wrapped on an axis that
/// repeats.
pub const SPRIG_KIND_IMAGE: u32 = 11;
/// One pass of a filter's Gaussian blur over the layer texture, along x, or along y with [`SPRIG_BLUR_DOWN`] in
/// [`SprigCold::flags`]: sigma in [`SprigCold::param`] (in device pixels), the blurred pass' rectangle on the page
/// in [`SprigCold::aux0`] (x, y, width, height; reads outside it are transparent) and its top-left texel in
/// [`SprigCold::radii`] x, y. Taps run from `-r` to `r`, `r = min(ceil(3 * sigma), 512)`, weighted
/// `exp(-i * i / (2 * sigma * sigma))` and divided by their sum.
pub const SPRIG_KIND_BLUR: u32 = 12;
/// A glyph of big or scaled text, drawn from its multi-channel signed distance field in the image atlas:
/// [`SprigCold::aux1`] is the field's top-left texel (u in the low 16 bits, v in the high) and its size (width
/// low, height high), and [`SprigCold::aux0`] z its texels to a pixel of the instance's rectangle. The field is
/// sampled bilinearly at `(p - rect.xy) * aux0.z - 0.5`, clamped to its edge texels; `d` is the median of red,
/// green and blue, less 0.5, and the coverage `clamp(d * 8 * s / aux0.z + 0.5, 0, 1)`, where `s` is how much the
/// instance's transform scales distances (1 for none). The color is the instance's.
pub const SPRIG_KIND_FIELD: u32 = 13;
/// A glyph with nothing but its atlas corner, in [`SprigInstance::more`], and no cold record: most of what a page
/// draws.
pub const SPRIG_KIND_BARE_GLYPH: u32 = 16;
/// The bits of [`SprigInstance::kind`] that are the kind.
pub const SPRIG_KIND_MASK: u32 = 0xffff;
/// The shift of the transition in [`SprigInstance::kind`]'s high bits.
pub const SPRIG_KIND_TRACK_SHIFT: u32 = 16;

/// A border's [`SprigCold::flags`]: side `s` (0 top, 1 right, 2 bottom, 3 left) is dashed when bit
/// `SPRIG_BORDER_DASHED << s` is set.
pub const SPRIG_BORDER_DASHED: u32 = 1;
/// A border's [`SprigCold::flags`]: every side is the instance's color, not its own in [`SprigCold::aux1`].
pub const SPRIG_BORDER_ONE_COLOR: u32 = 16;
/// A border's [`SprigCold::flags`]: side `s` is dotted when bit `SPRIG_BORDER_DOTTED << s` is set.
pub const SPRIG_BORDER_DOTTED: u32 = 32;
/// A gradient's flag in `aux1[0]`: its stops repeat.
pub const SPRIG_GRADIENT_REPEATING: u32 = 1;
/// A gradient's flag in `aux1[0]`: it's drawn in a tile, whose origin is in `aux1[1]` and `aux1[2]`, width in
/// `aux1[3]` (f32 bits) and height in [`SprigCold::param`].
pub const SPRIG_GRADIENT_TILED: u32 = 2;
/// A gradient's flag in `aux1[0]`: its tile repeats across.
pub const SPRIG_GRADIENT_TILE_X: u32 = 4;
/// A gradient's flag in `aux1[0]`: its tile repeats down.
pub const SPRIG_GRADIENT_TILE_Y: u32 = 8;
/// A blur's [`SprigCold::flags`]: it blurs along y, not x.
pub const SPRIG_BLUR_DOWN: u32 = 1;
/// A layer composite's [`SprigCold::flags`]: its texel (premultiplied) is multiplied by the 4x4 color matrix in
/// cold record [`SprigCold::stops`], whose rows are that record's `radii`, `aux0`, `aux1` (f32 bits) and its last
/// four words (`param` and the f32 bits of `stops`, `tracks`, `flags`), then clamped (alpha to 0..1, color to
/// 0..alpha).
pub const SPRIG_LAYER_MATRIX: u32 = 1;
/// A masked composite's [`SprigCold::flags`]: the mask shows by its luminance, not its alpha.
pub const SPRIG_MASKED_LUMINANCE: u32 = 1;
/// A masked composite's [`SprigCold::flags`]: the mask is inverted.
pub const SPRIG_MASKED_INVERTED: u32 = 2;
/// A clip record's [`SprigClip::flags`]: it fades what's drawn in it by its opacity, in `rect[0]`, instead of
/// clipping.
pub const SPRIG_CLIP_FADES: u32 = 1;
/// An image's flag in `aux1[2]`: it samples the nearest texel, not bilinear.
pub const SPRIG_IMAGE_NEAREST: u32 = 1;
/// An image's flag in `aux1[2]`: it repeats across.
pub const SPRIG_IMAGE_REPEAT_X: u32 = 2;
/// An image's flag in `aux1[2]`: it repeats down.
pub const SPRIG_IMAGE_REPEAT_Y: u32 = 4;
/// An image's flag in `aux1[2]`: another image meets its top side edge to edge, each pixel there wholly the one's
/// its center is in. Its right, bottom and left sides' flags follow, each the one before shifted left by one.
pub const SPRIG_IMAGE_JOIN_TOP: u32 = 8;
/// A transition record's flag in `head[0]`: it's a keyframe animation.
pub const SPRIG_TRACK_ANIMATION: u32 = 1 << 16;

/// What every instance has, in [`SPRIG_BUFFER_INSTANCES`]: 32 bytes. Its color is in [`SPRIG_BUFFER_COLORS`], at
/// the same index; the rest of it, unless it's a bare glyph, is cold record `more`.
///
/// The paint shader draws it over the device pixels its rectangle (padded by a shadow's blur, through its
/// transform) may touch inside its clips' bounds, out to whole pixels; a pixel's coverage is worked out at its
/// top-left corner `p`, the pixel's position in the target plus [`SprigGlobals::origin`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigInstance {
    /// Its rectangle in its transform's coordinates: x, y, width, height. A glyph's is its mask's: its top-left
    /// device pixel and size.
    pub rect: [f32; 4],
    /// Its kind ([`SPRIG_KIND_FILL`] and the rest) in the low 16 bits, and in the high 16 the transition it
    /// follows: its record after [`SprigGlobals::tracks`], or 0 for none. A transition sets a layer's opacity, a
    /// border's colors or anything else's color from the time.
    pub kind: u32,
    /// The clip record it's drawn in ([`SprigClip`]), 0 for none: its coverage is multiplied by that clip's and its
    /// parents', and its alpha by the fades they're in.
    pub clip: u32,
    /// The transform record it's drawn through ([`SprigXform`]), 0 for the identity.
    pub transform: u32,
    /// A bare glyph's atlas corner, u in the low 16 bits and v in the high; for any other kind, its cold record
    /// in [`SPRIG_BUFFER_COLDS`] (record 0 is all zeros).
    pub more: u32,
}

/// The rest of an instance that isn't a bare glyph, in [`SPRIG_BUFFER_COLDS`]: 64 bytes. What each field means
/// depends on the instance's kind.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigCold {
    /// The corner radii: top left, top right, bottom right, bottom left (each corner circular, at most half the
    /// rectangle's shorter side). A layer's, a blur's or a masked composite's are where its texture's rectangle starts: the
    /// layer's top-left texel in x, y and, for a masked composite, the mask's in z, w. A glyph painted with a
    /// path gradient has the matrix to the gradient's unit space here, its translation in `aux0` z, w.
    pub radii: [f32; 4],
    /// By kind: a gradient's geometry (see its kind); a border's widths (top, right, bottom, left); a shadow's
    /// box, which it isn't drawn inside (outset) or casts from (inset), as x, y, width, height; a glyph's atlas
    /// corner in x, y; a masked composite's mask rectangle on the page (x, y, width, height); a host canvas'
    /// texture position on the page in x, y.
    pub aux0: [f32; 4],
    /// By kind: a gradient's flags ([`SPRIG_GRADIENT_REPEATING`] and the rest) in x and its tile in y, z, w; a
    /// border's side colors (top, right, bottom, left); a shadow's box radii (f32 bits); a path gradient's focal
    /// point in x, y (f32 bits), whether it's radial in z and its spread in w (0 pad, 1 reflect, 2 repeat).
    pub aux1: [u32; 4],
    /// By kind: a shadow's or a blur's sigma; a layer's or masked composite's opacity; a tiled gradient's tile
    /// height.
    pub param: f32,
    /// A gradient's first stop in [`SPRIG_BUFFER_STOPS`]; a [`SPRIG_LAYER_MATRIX`] composite's matrix record.
    pub stops: u32,
    /// Reserved: 0.
    pub tracks: u32,
    /// By kind: a gradient's stop count; a border's [`SPRIG_BORDER_DASHED`], [`SPRIG_BORDER_ONE_COLOR`] and
    /// [`SPRIG_BORDER_DOTTED`] bits; a glyph's path gradient stop count (0 for a solid glyph); a masked
    /// composite's [`SPRIG_MASKED_LUMINANCE`] and [`SPRIG_MASKED_INVERTED`]; a layer composite's
    /// [`SPRIG_LAYER_MATRIX`]; a blur's [`SPRIG_BLUR_DOWN`].
    pub flags: u32,
}

/// A running transition or keyframe animation, in [`SPRIG_BUFFER_COLDS`] from record [`SprigGlobals::tracks`]
/// on: 64 bytes, the size of a cold record. Record 0 holds the time in `head[2]` (f32 bits, seconds from the
/// core's base); `sprig_core_set_time` writes only that.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigTrack {
    /// A transition's easing kind (0 a curve, 1 steps) with its step position `<< 8`, its step count, and its start
    /// and duration (f32 bits, seconds). A keyframe animation's has [`SPRIG_TRACK_ANIMATION`] in `head[0]`, and
    /// in `head[1]` its stop count, direction `<< 8`, fill `<< 10` and whether it's paused (`1 << 12`).
    pub head: [u32; 4],
    /// A transition's cubic Bézier curve: x1, y1, x2, y2. A keyframe animation's iteration count (-1 forever), the
    /// seconds it's held at while paused, and its first stop's record (u32 bits).
    pub ease: [f32; 4],
    /// Where it starts: four colors (a border's sides; one color in `from[0]`) or an opacity's f32 bits in
    /// `from[0]`. A keyframe stop's value.
    pub from: [u32; 4],
    /// Where it ends, as `from`.
    pub to: [u32; 4],
}

/// A clip or a fade, in [`SPRIG_BUFFER_CLIPS`]: 64 bytes. Record 0 clips nothing and fades nothing; its bounds are
/// the whole page.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigClip {
    /// The clip's rectangle in its transform's coordinates: x, y, width, height. A fade's opacity is in `rect[0]`;
    /// a clip path's mask size is in z, w.
    pub rect: [f32; 4],
    /// The clip's corner radii, as [`SprigCold::radii`]. `radii[3] < 0` marks a clip path: its mask is in the
    /// atlas at corner x, y, filtered bilinearly.
    pub radii: [f32; 4],
    /// The device pixels it and its parents let through: x0, y0, x1, y1. Instances are drawn only inside these.
    pub bounds: [f32; 4],
    /// The clip it's inside, 0 for none.
    pub parent: u32,
    /// The transform its rectangle is in.
    pub xform: u32,
    /// The fade that multiplies the alpha of what's drawn in it: itself, for a fade; its parent's, for a clip; 0
    /// for none.
    pub alpha: u32,
    /// [`SPRIG_CLIP_FADES`] for a fade, with the transition of its opacity in the high 16 bits.
    pub flags: u32,
}

/// A 2D transform, in [`SPRIG_BUFFER_XFORMS`]: 64 bytes. Record 0 is the identity. A point (x, y) goes to
/// (`m[0] x + m[2] y + t[0]`, `m[1] x + m[3] y + t[1]`); `im` and `it` undo it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigXform {
    /// The matrix: a, b, c, d.
    pub m: [f32; 4],
    /// The translation in x, y; how much it scales distances in z (0 or less flattens everything, which then
    /// draws nothing); 0 in w when it only moves things, so coverage is exact, else 1.
    pub t: [f32; 4],
    /// The inverse's matrix.
    pub im: [f32; 4],
    /// The inverse's translation in x, y. When `it[3]` is nonzero the record only moves by `t[0]`, `t[1]` from its
    /// parent's, whose index is `it[2]`'s bits: compose them before use (the parent's matrix, its translation
    /// plus its matrix times this move, its inverse's translation minus the move).
    pub it: [f32; 4],
}

/// A gradient stop, in [`SPRIG_BUFFER_STOPS`]: 8 bytes. Colors interpolate in premultiplied sRGB.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigStop {
    /// Where it is along the gradient, from 0 to 1 (a repeating gradient's may go past).
    pub offset: f32,
    /// Its color.
    pub color: u32,
}

/// A pass's uniforms, in [`SPRIG_BUFFER_GLOBALS`] at `pass * SPRIG_GLOBALS_STRIDE`: 32 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigGlobals {
    /// The size of the target the pass draws into, in pixels: the vertex shader maps page pixel `origin + q` to
    /// position `q` of a viewport this size.
    pub size: [f32; 2],
    /// The page pixel at the target's top-left corner.
    pub origin: [f32; 2],
    /// The record in [`SPRIG_BUFFER_COLDS`] the transitions' records start from.
    pub tracks: u32,
    /// Padding: 0.
    pub pad: [u32; 3],
}

/// An effect's shape, in [`SPRIG_BUFFER_EFFECTS`]: 80 bytes, drawn by the effect shader from a signed distance.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigFxInstance {
    /// Its kind and flags, its start color and its end color (straight alpha), and 0.
    pub u: [u32; 4],
    /// A segment's ends; a disc's, ring's, arc's or pie's center in x, y; a rectangle's center and half size.
    pub ab: [f32; 4],
    /// A segment's points before and after it on its polyline; an arc's middle direction and the cosine and sine
    /// of half its sweep.
    pub pn: [f32; 4],
    /// Two radii (a segment's half widths at each end; a disc's radius and a ring's half thickness; a rectangle's
    /// corner radius and half its stroke), the glow's radius and strength.
    pub rg: [f32; 4],
    /// The dash and gap lengths, the distance along the line at the segment's start, and the feather.
    pub dash: [f32; 4],
}

/// An effect draw's uniforms, in [`SPRIG_BUFFER_EFFECT_GLOBALS`]: 32 bytes. A shape's point `q` is drawn at
/// `q * scale + offset` in a target of `size`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigFxGlobals {
    /// The target's size in pixels.
    pub size: [f32; 2],
    /// Where the shapes' origin is in the target.
    pub offset: [f32; 2],
    /// Target pixels per unit of the shapes.
    pub scale: f32,
    /// Padding: 0.
    pub pad: [f32; 3],
}

const _: () = assert!(size_of::<SprigInstance>() == 32);
const _: () = assert!(size_of::<SprigCold>() == 64);
const _: () = assert!(size_of::<SprigTrack>() == 64);
const _: () = assert!(size_of::<SprigClip>() == 64);
const _: () = assert!(size_of::<SprigXform>() == 64);
const _: () = assert!(size_of::<SprigStop>() == 8);
const _: () = assert!(size_of::<SprigGlobals>() == 32);
const _: () = assert!(size_of::<SprigFxInstance>() == 80);
const _: () = assert!(size_of::<SprigFxGlobals>() == 32);

// What the records and numbers above must agree with in the render core (the private ones are checked against
// the shader's source by the tests).
const _: () = assert!(SPRIG_INSTANCE_STRIDE as u64 == sprig::render::INSTANCE_STRIDE);
const _: () = assert!(SPRIG_INSTANCE_STRIDE as usize == size_of::<SprigInstance>());
const _: () = assert!(SPRIG_COLD_STRIDE as usize == size_of::<SprigCold>());
const _: () = assert!(SPRIG_CLIP_STRIDE as usize == size_of::<SprigClip>());
const _: () = assert!(SPRIG_STOP_STRIDE as usize == size_of::<SprigStop>());
const _: () = assert!(SPRIG_XFORM_STRIDE as usize == size_of::<SprigXform>());
const _: () = assert!(SPRIG_GLOBALS_SIZE as u64 == sprig::render::GLOBALS_SIZE);
const _: () = assert!(SPRIG_GLOBALS_SIZE as usize == size_of::<SprigGlobals>());
const _: () = assert!(SPRIG_GLOBALS_STRIDE as u64 == sprig::render::GLOBALS_STRIDE);
const _: () = assert!(SPRIG_FX_INSTANCE_STRIDE as u64 == sprig::fx::INSTANCE_STRIDE);
const _: () = assert!(SPRIG_FX_INSTANCE_STRIDE as usize == size_of::<SprigFxInstance>());
const _: () = assert!(size_of::<SprigFxInstance>() == size_of::<sprig::fx::Instance>());
const _: () = assert!(SPRIG_FX_GLOBALS_SIZE as usize == size_of::<SprigFxGlobals>());
const _: () = assert!(SPRIG_ATLAS_BUDGET == sprig::render::ATLAS_BUDGET);
const _: () = assert!(SPRIG_LAYER_BUDGET == sprig::render::LAYER_BUDGET);
const _: () = assert!(SPRIG_IMAGE_ATLAS_BUDGET == sprig::render::IMAGE_ATLAS_BUDGET);
const _: () = assert!(SPRIG_ATLAS_PAGE == sprig::render::ATLAS_PAGE);
const _: () = assert!(SPRIG_BUFFER_COUNT as usize == sprig::render::Buffer::ALL.len());

/// The render core's buffer for number `b`, if there's one.
pub(crate) fn buffer_of(b: SprigBuffer) -> Option<sprig::render::Buffer> {
    sprig::render::Buffer::ALL.get(b as usize).copied()
}

/// The number of buffer `b`: its place in [`sprig::render::Buffer::ALL`].
pub(crate) fn buffer_number(b: sprig::render::Buffer) -> SprigBuffer {
    sprig::render::Buffer::ALL.iter().position(|&x| x == b).unwrap_or(0) as SprigBuffer
}

/// What a pass item draws (see [`SprigPassItem`]): instances.
pub const SPRIG_ITEM_INSTANCES: u32 = 0;
/// A child layer's composite, or a rounded canvas'.
pub const SPRIG_ITEM_LAYER: u32 = 1;
/// What a mask masks, composited through the mask.
pub const SPRIG_ITEM_MASKED: u32 = 2;
/// Where the host draws a canvas.
pub const SPRIG_ITEM_HOST: u32 = 3;
/// An effect's shapes.
pub const SPRIG_ITEM_EFFECT: u32 = 4;
/// A backdrop filter: a copy of the target under it, filtered.
pub const SPRIG_ITEM_BACKDROP: u32 = 5;
/// Draw `first..end` using `texture` as the image texture, then restore the image atlas.
pub const SPRIG_ITEM_IMAGE: u32 = 6;
/// No pass: a masked composite whose mask drew nothing.
pub const SPRIG_NO_PASS: u32 = u32::MAX;

/// One thing a pass draws, in order.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigPassItem {
    /// [`SPRIG_ITEM_INSTANCES`] and the rest.
    pub kind: u32,
    /// For [`SPRIG_ITEM_LAYER`] and [`SPRIG_ITEM_MASKED`], the pass whose texture it composites; for
    /// [`SPRIG_ITEM_BACKDROP`], the pass to copy into; else [`SPRIG_NO_PASS`].
    pub pass: u32,
    /// For [`SPRIG_ITEM_MASKED`], the mask's pass, or [`SPRIG_NO_PASS`] when the mask drew nothing; else
    /// [`SPRIG_NO_PASS`].
    pub mask_pass: u32,
    /// For [`SPRIG_ITEM_HOST`], the canvas, for `sprig_core_host_place`; for [`SPRIG_ITEM_EFFECT`], the effect, for
    /// `sprig_core_effect_place`; for [`SPRIG_ITEM_BACKDROP`], the backdrop, for `sprig_core_backdrop_copy`; else 0.
    pub index: u32,
    /// The first instance it draws (for a composite, its one instance).
    pub first: u32,
    /// One past the last instance it draws.
    pub end: u32,
    /// For SPRIG_ITEM_IMAGE, the opaque nonzero key passed to sprig_document_set_image_texture; else zero.
    pub texture: u64,
}

const _: () = assert!(size_of::<SprigPassItem>() == 32);
