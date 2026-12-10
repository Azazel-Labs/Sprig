//! The buffers and textures a backend keeps, and the writes it copies into them.

use super::*;

/// One of the buffers the shader reads (see the crate's bindings).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Buffer {
    /// The instances, a vertex buffer.
    Instances,
    /// Each instance's color, a vertex buffer.
    Colors,
    /// The rest of each instance that isn't a glyph, then the transitions' records: a storage buffer.
    Colds,
    /// Clip records, a storage buffer.
    Clips,
    /// Gradient stops, a storage buffer.
    Stops,
    /// Transform records, a storage buffer.
    Xforms,
    /// Each pass's uniforms, [`GLOBALS_STRIDE`] bytes apart: a uniform buffer.
    Globals,
    /// The effects' shapes ([`sprig_fx::Instance`]s), a vertex buffer for the [`sprig_fx::SHADER`] pipeline.
    Effects,
    /// The uniforms of each effect's draw, [`GLOBALS_STRIDE`] bytes apart (see [`EffectPlace::globals`]): a
    /// uniform buffer for the [`sprig_fx::SHADER`] pipeline.
    EffectGlobals,
}

impl Buffer {
    /// Every buffer, in order.
    pub const ALL: [Buffer; 9] = [
        Buffer::Instances,
        Buffer::Colors,
        Buffer::Colds,
        Buffer::Clips,
        Buffer::Stops,
        Buffer::Xforms,
        Buffer::Globals,
        Buffer::Effects,
        Buffer::EffectGlobals,
    ];

    /// The bytes it starts with room for.
    pub(crate) const START: [u64; 9] = [
        64 * 1024,
        4 * 1024,
        16 * 1024,
        4 * 1024,
        1024,
        1024,
        4 * GLOBALS_STRIDE,
        1024,
        GLOBALS_STRIDE,
    ];
}

/// What a write copies: one of the core's own records, by element (bytes for the uniforms).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Src {
    Hot,
    Colors,
    Colds,
    Clips,
    Stops,
    Xforms,
    Globals,
    /// The transitions' records, after the cold records.
    Tracks,
    /// The time transitions are drawn at, in the first transition record.
    Time,
    /// The effects' shapes.
    Effects,
    /// The effects' uniforms, in bytes.
    EffectGlobals,
}

/// A write waiting for a backend: a range of a record.
#[derive(Clone, Debug)]
pub(crate) struct Write {
    pub(crate) src: Src,
    pub(crate) range: Range<usize>,
}

/// Bytes for a backend to copy into one of its buffers.
#[derive(Clone, Copy, Debug)]
pub struct BufferWrite<'a> {
    /// The buffer.
    pub buffer: Buffer,
    /// Where in it, in bytes: a multiple of four.
    pub offset: u64,
    /// What to write there: a multiple of four bytes.
    pub data: &'a [u8],
}

/// Coverage for a backend to copy into the atlas texture.
#[derive(Clone, Copy, Debug)]
pub struct AtlasWrite<'a> {
    /// The top-left texel.
    pub x: u32,
    pub y: u32,
    /// The size, in texels.
    pub width: u32,
    pub height: u32,
    /// One byte a texel, row after row, `width` bytes a row.
    pub pixels: &'a [u8],
}

/// Image texels for a backend to copy into the image atlas texture.
#[derive(Clone, Copy, Debug)]
pub struct ImageWrite<'a> {
    /// The top-left texel.
    pub x: u32,
    pub y: u32,
    /// The size, in texels.
    pub width: u32,
    pub height: u32,
    /// Four bytes a texel (premultiplied RGBA, sRGB-encoded), row after row, `width * 4` bytes a row.
    pub pixels: &'a [u8],
}

/// Where the host draws one `canvas`, in its pass's target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostPlace {
    /// The canvas element.
    pub node: NodeId,
    /// The target's size in pixels.
    pub target_size: (u32, u32),
    /// The page pixel at the target's top-left corner.
    pub origin: (f32, f32),
    /// The canvas's content box in target pixels: x, y, width, height. Set it as the viewport.
    pub rect: [f32; 4],
    /// Its corner radii, `[top-left, top-right, bottom-right, bottom-left]`. Sprig rounds the corners when it
    /// composites a canvas's own texture, so the host can ignore them.
    pub radii: [f32; 4],
    /// The target pixels the host may change: x, y, width, height. Set it as the scissor: outside it is the
    /// rest of the page.
    pub scissor: [u32; 4],
}
