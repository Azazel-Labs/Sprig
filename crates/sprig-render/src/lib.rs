//! Sprig's render core: the draw data of a display list, for any GPU API.
//!
//! A [`RenderCore`] turns a [`DisplayList`] into compact instance records, one per fill, border, shadow or glyph,
//! drawn as instanced quads by one shader ([`SHADER`], in WGSL) whose fragment stage computes the same analytic
//! coverage as the CPU reference renderer ([`sprig_paint::cpu`]). Glyphs and vector paths are rasterized once, by
//! the CPU reference's rasterizer, into an atlas of coverage, so text matches it pixel for pixel. The atlas is held
//! to a budget ([`RenderCore::set_atlas_budget`]): past it, the pages of masks a frame doesn't draw are let go of,
//! least recently used first. Images ([`Cmd::Image`]) draw from a second atlas, of RGBA8 texels, which holds the
//! mip level each draws (see [`sprig_paint::cpu::image_sampling`]) and is held to a budget of its own
//! ([`RenderCore::set_image_atlas_budget`]). Opacity layers, masks and rounded canvases draw into textures of their
//! own and composite back.
//!
//! It owns no GPU objects. A backend (Sprig's wgpu renderer, or one for an engine's own renderer) owns seven
//! buffers, two atlas textures and the passes' textures, and after each call that changes the draw data:
//!
//! 1. makes each [`Buffer`] at least [`RenderCore::capacity`] bytes, replacing a smaller one (its contents are
//!    written whole after any growth, so the new one can start empty), and the atlas texture
//!    [`RenderCore::atlas_size`] texels square (R8 unorm; one replaced starts empty, and the core sends every mask
//!    again; a mask may be written over another the core let go of, and its texel of padding isn't written, so
//!    nothing may sample past a mask's own texels), and the image atlas texture [`RenderCore::image_atlas_size`]
//!    texels square (RGBA8 unorm, not sRGB; one replaced starts empty, and the core sends every image again);
//! 2. copies [`RenderCore::atlas_writes`], [`RenderCore::image_writes`] and [`RenderCore::writes`] in order, then
//!    calls [`RenderCore::clear_writes`];
//! 3. after [`RenderCore::prepare`] (or a [`RenderCore::patch`] that returned `false`), makes a texture of
//!    each of [`RenderCore::targets`]' sizes, for the layer passes ([`Pass::target`]) to share;
//! 4. draws the targets from last to first, then the frame: deeper layers' textures come later, so a layer is
//!    finished before the pass that composites it. Each target is one render pass, cleared to transparent and
//!    drawn with the viewport its size, in which each of its passes draws scissored to its own rectangle
//!    ([`Pass::offset`], [`Pass::size`]) with its own uniforms.
//!
//! Writes wait until then, so a backend may make several calls first: each write names its range of the core's
//! own copy, and is read when it's copied.
//!
//! # Bindings
//!
//! The shader's entry points are `vs` and `fs`; it draws a triangle strip of four vertices per instance, blended
//! with premultiplied alpha (`one`, `one - src alpha`) into a non-sRGB target (Sprig blends in sRGB, as browsers
//! do).
//!
//! - Vertex buffer 0: [`Buffer::Instances`], stepped per instance, [`INSTANCE_STRIDE`] bytes: `float32x4` at
//!   location 0 (offset 0) and `uint32x4` at location 1 (offset 16).
//! - Vertex buffer 1: [`Buffer::Colors`], stepped per instance, 4 bytes: `uint32` at location 2.
//! - Group 0: binding 0 is [`Buffer::Globals`], a uniform buffer bound [`GLOBALS_SIZE`] bytes at a time, at
//!   dynamic offset `pass * GLOBALS_STRIDE`; bindings 1, 2, 4 and 5 are the read-only storage buffers
//!   [`Buffer::Clips`], [`Buffer::Stops`], [`Buffer::Xforms`] and [`Buffer::Colds`]; binding 3 is the atlas
//!   and binding 6 the image atlas (2D float textures, read unfiltered: a 1 by 1 texture will do for the image
//!   atlas until an image is written).
//! - Group 1: two 2D float textures read unfiltered, a layer's and a mask's: what [`PassItem::Layer`] and
//!   [`PassItem::Masked`] composite, and a 1 by 1 texture for each otherwise.
//!
//! The root pass is loaded, or cleared to a backdrop of the host's own (its canvas color, [`RenderCore::canvas`],
//! is its first instance); the others are cleared to transparent.
mod atlas;
mod buffers;
mod build;
mod cmd;
mod filter;
mod passes;
mod patch;
mod records;
mod render_core;
mod tracks;

pub use atlas::*;
pub use buffers::*;
use build::*;
use filter::*;
pub use passes::*;
use records::*;
pub use render_core::*;

use sprig_hash::{FastHasher, FastMap};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use sprig_paint::cpu::{
    GlyphMask, MaskScratch, Xf, blur_mask, clip_key, clip_mask_with, glyph_mask, host_shape, image_sampling,
    level_sampling, path_mask_with, round_px, snap_glyph, snap_glyph_x, snap_glyph_y, snap_path,
};
use sprig_paint::sprig_image::Image;
use sprig_paint::vector::{self, MaskKey};
use sprig_paint::{
    Brush, ClipPath, Cmd, Dash, DisplayList, GlyphPos, NodeId, Paint, RRect, Rgba8, Splice, Spread, Stop, Tile, fit,
};
use sprig_style::transition::{AnimatedValue, Easing, StepPosition, Track};
use sprig_style::values::Color;
use sprig_text::{FontId, GlyphSource};

/// The paint shader, in WGSL: one pipeline draws everything. Translate it with a shader compiler (naga, Tint)
/// for a backend that doesn't take WGSL.
pub const SHADER: &str = concat!(include_str!("paint.wgsl"), include_str!("paint_wgpu.wgsl"));
/// The paint math alone, without bindings or entry points: [`SHADER`] is it and the wgpu renderer's bindings.
/// It reads its records through `sprig_*` accessors that whoever binds them defines (see paint_wgpu.wgsl).
pub const SHADER_CORE: &str = include_str!("paint.wgsl");

/// The bytes of one instance in [`Buffer::Instances`].
pub const INSTANCE_STRIDE: u64 = size_of::<Hot>() as u64;

/// The bytes of one pass's uniforms in [`Buffer::Globals`], as bound.
pub const GLOBALS_SIZE: u64 = size_of::<Globals>() as u64;

const FILL: u32 = 0;
/// How far from the page's origin, each way, the canvas color's instance reaches, in device pixels.
const CANVAS_REACH: f32 = 1048576.0;
const LINEAR: u32 = 1;
const RADIAL: u32 = 2;
const BORDER: u32 = 3;
const SHADOW: u32 = 4;
const INSET: u32 = 5;
const GLYPH: u32 = 6;
const LAYER: u32 = 7;
const HOST: u32 = 8;
const MASKED: u32 = 9;
const CONIC: u32 = 10;
const IMAGE: u32 = 11;
/// One pass of a filter's blur, of the layer it's drawn with: along x, or along y with flag [`BLUR_DOWN`]
/// (`BLUR` in `paint.wgsl`).
const BLUR: u32 = 12;
/// A glyph drawn from its distance field in the image atlas (paint.wgsl `FIELD`).
const FIELD: u32 = 13;
/// A [`BLUR`]'s flag: it blurs along y.
const BLUR_DOWN: u32 = 1;
/// A [`LAYER`] composite's flag: its color goes through the matrix in the cold record its `stops` names (a
/// filter's; `LAYER_MATRIX` in `paint.wgsl`).
const LAYER_MATRIX: u32 = 1;
/// A glyph with nothing but its atlas corner (a text glyph, or a solid path's mask), in the instance buffer only:
/// the shader draws it as a [`GLYPH`] (`BARE_GLYPH` in `paint.wgsl`).
const BARE_GLYPH: u32 = 16;
/// The bits of a [`Hot::kind`] that are the kind; above them is the transition the instance follows, if any (see
/// [`tag`]).
const KIND: u32 = 0xffff;
/// A border's flag, after its four dashed sides': every side is the instance's color (`ONE_COLOR` in
/// `paint.wgsl`), so recoloring it writes only that.
const ONE_COLOR: u32 = 16;
/// A border's flags, after that: its dotted sides, from top to left (`DOTTED` in `paint.wgsl`).
const DOTTED: u32 = 32;
// A gradient's flags in aux1.x: its stops repeat; it's drawn in a tile; the tile repeats across; and down.
const REPEATING: u32 = 1;
const TILED: u32 = 2;
const TILE_X: u32 = 4;
const TILE_Y: u32 = 8;
/// An image's flags, in aux1.z: the nearest texel rather than four blended, and each axis that repeats.
const IMAGE_NEAREST: u32 = 1;
const IMAGE_REPEAT_X: u32 = 2;
const IMAGE_REPEAT_Y: u32 = 4;
/// An image's sides another meets edge to edge, after that, from top to left (`IMAGE_JOIN_TOP` in `paint.wgsl`).
const IMAGE_JOIN_TOP: u32 = 8;
/// Side of the glyph atlas texture to start with; it doubles when a page's masks don't fit, up to its budget's side
/// (see [`RenderCore::set_atlas_budget`]).
const ATLAS_SIZE: u32 = 2048;
/// The bytes the atlas of glyph and path masks may take to begin with (see [`RenderCore::set_atlas_budget`]): 16 MiB,
/// a texture 4096 texels square.
pub const ATLAS_BUDGET: u64 = 1 << 24;
/// Side of the image atlas texture to start with; it doubles when a page's images don't fit, up to its budget's
/// side (see [`RenderCore::set_image_atlas_budget`]).
const IMAGE_ATLAS_SIZE: u32 = 1024;
/// The bytes the atlas of images may take to begin with (see [`RenderCore::set_image_atlas_budget`]): 64 MiB, a
/// texture 4096 texels square at four bytes a texel.
pub const IMAGE_ATLAS_BUDGET: u64 = 1 << 26;

/// The side of the biggest atlas `bytes` holds, in whole pages: at least one, at most a `max`-texel texture's.
fn atlas_side(bytes: u64, max: u32) -> u32 {
    let side = bytes.isqrt().min(u64::from(max)) as u32;
    (side / PAGE).max(1) * PAGE
}
/// Stride of the per-pass uniforms (the minimum uniform offset alignment WebGPU guarantees).
pub const GLOBALS_STRIDE: u64 = 256;

/// The texels a frame's layers may have to begin with (see [`RenderCore::set_layer_budget`]): 128 MiB of
/// RGBA8, four 4K frames' worth.
pub const LAYER_BUDGET: u64 = 1 << 25;

#[cfg(test)]
mod tests;
