//! Sprig's images: pixels from an image file, or from the host, ready to draw.
//!
//! An [`Image`] is made once, from a file's bytes ([`Image::decode`]: PNG, QOI, BMP, TGA, DDS or KTX2, told
//! apart by their first bytes), from RGBA8 pixels ([`Image::from_rgba8`]), or from GPU blocks
//! ([`Image::from_blocks`]: BC1 to BC7, as DDS and KTX2 files hold them), and shared as an `Arc<Image>`. What
//! draws it asks for the mip level that suits the size it's drawn at ([`Image::level_for`]) as premultiplied
//! RGBA8 ([`Image::rgba`]): each level is made the first time it's asked for (decoded from its blocks, or halved
//! from the level above), then kept, so an image drawn small never decodes its full size.
//!
//! Colors stay as the file has them, sRGB-encoded, and alpha is premultiplied in that encoding, as browsers do
//! (Sprig blends in sRGB). An image is the same image as another only if it's the same `Image`: equality and
//! hashing go by [`Image::id`], never by its pixels.
//!
//! ```
//! use sprig_image::Image;
//!
//! // A 2 by 1 image: red, and half-transparent white.
//! let image = Image::from_rgba8(2, 1, vec![255, 0, 0, 255, 255, 255, 255, 128]).unwrap();
//! assert_eq!(image.rgba(0), &[255, 0, 0, 255, 128, 128, 128, 128]);
//! // Its 1 by 1 level averages them.
//! assert_eq!(image.level_size(1), (1, 1));
//! assert_eq!(image.levels(), 2);
//! ```

mod bc;
mod bmp;
mod dds;
mod ktx2;
mod qoi;
mod tga;

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

pub use bc::decode_blocks;

/// The widest and tallest image there may be, in pixels: wider than any GPU's textures, but past it an image is
/// more likely a broken file than a picture.
pub const MAX_SIDE: u32 = 1 << 15;

/// A GPU block format: 4 by 4 pixels a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// Colors and a 1-bit alpha, 8 bytes a block.
    Bc1,
    /// BC1 whose blocks are never transparent: a block of three colors has black for its fourth.
    Bc1Opaque,
    /// Colors and a 4-bit alpha, 16 bytes a block.
    Bc2,
    /// Colors and an interpolated alpha, 16 bytes a block.
    Bc3,
    /// One channel, 8 bytes a block, drawn gray.
    Bc4,
    /// Two channels, 16 bytes a block, drawn as red and green.
    Bc5,
    /// Colors and alpha in eight modes, 16 bytes a block.
    Bc7,
}

impl Format {
    /// The bytes of one 4 by 4 block.
    pub fn block_bytes(self) -> usize {
        match self {
            Format::Bc1 | Format::Bc1Opaque | Format::Bc4 => 8,
            Format::Bc2 | Format::Bc3 | Format::Bc5 | Format::Bc7 => 16,
        }
    }

    /// The bytes of a `width` by `height` level in this format.
    pub fn level_bytes(self, width: u32, height: u32) -> usize {
        width.div_ceil(4) as usize * height.div_ceil(4) as usize * self.block_bytes()
    }
}

/// Why an image couldn't be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A kind of file, or a form of one, that Sprig doesn't read (yet).
    Unsupported(&'static str),
    /// Bytes that aren't the file they start like.
    Malformed(&'static str),
    /// No pixels, or a side past [`MAX_SIDE`].
    Size(u32, u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unsupported(what) => write!(f, "unsupported image: {what}"),
            Error::Malformed(what) => write!(f, "malformed image: {what}"),
            Error::Size(w, h) => write!(f, "an image can't be {w} by {h} pixels"),
        }
    }
}

impl std::error::Error for Error {}

/// What an image's pixels come from.
enum Source {
    /// Premultiplied RGBA8, in the first of [`Image::cache`].
    Rgba,
    /// No CPU pixels: a texture supplied by the rendering host.
    External,
    /// GPU blocks: the levels the file had, at least the first.
    Blocks {
        format: Format,
        levels: Vec<Box<[u8]>>,
        premultiplied: bool,
        /// Whether its colors are linear, so they're encoded as sRGB when decoded.
        linear: bool,
    },
}

/// An image, drawn by `img` elements and `url()` backgrounds: see the [crate docs](crate).
pub struct Image {
    id: u64,
    width: u32,
    height: u32,
    source: Source,
    texture: Option<u64>,
    /// Each mip level's premultiplied RGBA8, made the first time it's asked for.
    cache: Box<[OnceLock<Box<[u8]>>]>,
}

/// Every image's id, counted from 1.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// How many mip levels a `width` by `height` image has, halving down to 1 by 1.
fn chain(width: u32, height: u32) -> usize {
    (32 - width.max(height).leading_zeros()) as usize
}

fn check(width: u32, height: u32) -> Result<(), Error> {
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(Error::Size(width, height));
    }
    Ok(())
}

impl Image {
    fn new(width: u32, height: u32, source: Source) -> Image {
        Image {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            source,
            texture: None,
            cache: (0..chain(width, height)).map(|_| OnceLock::new()).collect(),
        }
    }

    /// An engine texture, identified by an opaque nonzero host key. GPU backends bind the host's texture;
    /// CPU rendering is transparent unless a reference image is provided with [`Image::with_texture`].
    /// The texture is single-sampled, with premultiplied, sRGB-encoded RGBA values and a non-sRGB view.
    /// Its dimensions must match. Sprig does not own the texture or synchronize host writes to it.
    pub fn external(width: u32, height: u32, key: u64) -> Result<Image, Error> {
        check(width, height)?;
        Image::new(width, height, Source::External).with_texture(key)
    }

    /// Uses this image as the CPU reference for a host texture. GPU rendering reads mip zero of the host
    /// texture directly, without atlas copies. The reference must have the same size and content for parity.
    pub fn with_texture(mut self, key: u64) -> Result<Image, Error> {
        if key == 0 {
            return Err(Error::Malformed("an external texture key must be nonzero"));
        }
        self.texture = Some(key);
        // External textures use mip zero on every backend; references must use the same sampling.
        self.cache = self.cache.into_vec().into_iter().take(1).collect();
        Ok(self)
    }

    /// The opaque host texture key, if this is an external image.
    pub fn texture_key(&self) -> Option<u64> {
        self.texture
    }

    /// An image of straight-alpha RGBA8 pixels, rows top to bottom.
    pub fn from_rgba8(width: u32, height: u32, mut pixels: Vec<u8>) -> Result<Image, Error> {
        check(width, height)?;
        if pixels.len() != width as usize * height as usize * 4 {
            return Err(Error::Malformed("the pixels aren't width * height * 4 bytes"));
        }
        premultiply(&mut pixels);
        Image::from_premultiplied_rgba8(width, height, pixels)
    }

    /// An image of RGBA8 pixels whose colors are already multiplied by their alpha, rows top to bottom.
    pub fn from_premultiplied_rgba8(width: u32, height: u32, pixels: Vec<u8>) -> Result<Image, Error> {
        check(width, height)?;
        if pixels.len() != width as usize * height as usize * 4 {
            return Err(Error::Malformed("the pixels aren't width * height * 4 bytes"));
        }
        let image = Image::new(width, height, Source::Rgba);
        let _ = image.cache[0].set(pixels.into_boxed_slice());
        Ok(image)
    }

    /// An image of GPU blocks: its first mip level, and as many after it as there are (each half the last's
    /// size, rounded down, at least 1), each [`Format::level_bytes`] long. Its colors are sRGB-encoded, and
    /// multiplied by their alpha if `premultiplied`.
    pub fn from_blocks(
        width: u32,
        height: u32,
        format: Format,
        levels: Vec<Vec<u8>>,
        premultiplied: bool,
    ) -> Result<Image, Error> {
        Image::blocks(width, height, format, levels, premultiplied, false)
    }

    fn blocks(
        width: u32,
        height: u32,
        format: Format,
        levels: Vec<Vec<u8>>,
        premultiplied: bool,
        linear: bool,
    ) -> Result<Image, Error> {
        check(width, height)?;
        if levels.is_empty() || levels.len() > chain(width, height) {
            return Err(Error::Malformed(
                "an image's blocks need from one level to a whole mip chain",
            ));
        }
        for (i, level) in levels.iter().enumerate() {
            let (w, h) = size_at(width, height, i as u32);
            if level.len() != format.level_bytes(w, h) {
                return Err(Error::Malformed("a level's blocks aren't the bytes its size needs"));
            }
        }
        let levels = levels.into_iter().map(Vec::into_boxed_slice).collect();
        Ok(Image::new(
            width,
            height,
            Source::Blocks {
                format,
                levels,
                premultiplied,
                linear,
            },
        ))
    }

    /// An image from a file's bytes: PNG (its first frame), QOI, BMP, TGA, DDS (its first image) or KTX2 (its
    /// first image, uncompressed or in BC blocks, not supercompressed), by its first bytes; TGA, which has
    /// none to tell it by, when nothing else matches.
    pub fn decode(bytes: &[u8]) -> Result<Image, Error> {
        match bytes {
            [0x89, b'P', b'N', b'G', ..] => decode_png(bytes),
            [b'q', b'o', b'i', b'f', ..] => qoi::decode(bytes),
            [b'B', b'M', ..] => bmp::decode(bytes),
            [b'D', b'D', b'S', b' ', ..] => dds::decode(bytes),
            [0xab, b'K', b'T', b'X', b' ', b'2', b'0', ..] => ktx2::decode(bytes),
            [0xff, 0xd8, 0xff, ..] => Err(Error::Unsupported("JPEG")),
            [b'G', b'I', b'F', b'8', ..] => Err(Error::Unsupported("GIF")),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Err(Error::Unsupported("WebP")),
            [0xab, b'K', b'T', b'X', b' ', b'1', b'1', ..] => Err(Error::Unsupported("KTX 1")),
            _ => tga::decode(bytes),
        }
    }

    /// What tells this image apart from every other: equal images have equal ids, and only they do.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Its width and height, in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Its mip levels, halving down to 1 by 1: level 0 is the image.
    pub fn levels(&self) -> u32 {
        self.cache.len() as u32
    }

    /// The size of mip level `level` (past the last, the last's).
    pub fn level_size(&self, level: u32) -> (u32, u32) {
        size_at(self.width, self.height, level.min(self.levels() - 1))
    }

    /// The level to draw at `scale` image pixels a drawn pixel (the less shrunk way, for one drawn squashed):
    /// the smallest that has at least one pixel for each drawn.
    pub fn level_for(&self, scale: f32) -> u32 {
        if scale.is_nan() || scale < 2.0 {
            return 0;
        }
        (scale.log2().floor() as u32).min(self.levels() - 1)
    }

    /// Its block format, for one made of blocks.
    pub fn format(&self) -> Option<Format> {
        match &self.source {
            Source::Rgba | Source::External => None,
            Source::Blocks { format, .. } => Some(*format),
        }
    }

    /// The blocks of mip level `level`, for one made of blocks that has that level: for a backend that keeps
    /// them compressed on the GPU.
    pub fn blocks_at(&self, level: u32) -> Option<&[u8]> {
        match &self.source {
            Source::Rgba | Source::External => None,
            Source::Blocks { levels, .. } => levels.get(level as usize).map(|l| &l[..]),
        }
    }

    /// Mip level `level` (past the last, the last) in premultiplied RGBA8, rows top to bottom: made the first
    /// time it's asked for, from the image's blocks or by halving the level above (averaging each 2 by 2
    /// square), then kept.
    pub fn rgba(&self, level: u32) -> &[u8] {
        let level = level.min(self.levels() - 1);
        self.cache[level as usize].get_or_init(|| self.make(level))
    }

    /// Whether mip level `level` is ready, so [`Image::rgba`] won't make it.
    pub fn has_level(&self, level: u32) -> bool {
        self.cache.get(level as usize).is_some_and(|c| c.get().is_some())
    }

    /// Lets go of the levels made from blocks or from the level above, to be made again when asked for: what
    /// an image keeps besides its own pixels.
    pub fn trim(&mut self) {
        let keep = usize::from(matches!(self.source, Source::Rgba));
        for c in &mut self.cache[keep..] {
            c.take();
        }
    }

    fn make(&self, level: u32) -> Box<[u8]> {
        let (w, h) = self.level_size(level);
        if matches!(self.source, Source::External) {
            return vec![0; w as usize * h as usize * 4].into_boxed_slice();
        }
        if let Source::Blocks {
            format,
            levels,
            premultiplied,
            linear,
        } = &self.source
            && let Some(blocks) = levels.get(level as usize)
        {
            let mut out = vec![0; w as usize * h as usize * 4];
            decode_blocks(*format, blocks, w, h, &mut out);
            if *linear {
                encode_srgb(&mut out);
            }
            if !*premultiplied {
                premultiply(&mut out);
            }
            return out.into_boxed_slice();
        }
        // Level 0 always comes from the source.
        let (pw, ph) = self.level_size(level - 1);
        halve(self.rgba(level - 1), pw, ph)
    }
}

/// The size of mip level `level` of a `width` by `height` image.
fn size_at(width: u32, height: u32, level: u32) -> (u32, u32) {
    ((width >> level).max(1), (height >> level).max(1))
}

/// A level half the size of `src` (`w` by `h`, rounded down, at least 1), each pixel the average of the 2 by 2
/// square it covers (clamped at an odd edge).
fn halve(src: &[u8], w: u32, h: u32) -> Box<[u8]> {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![0u8; nw as usize * nh as usize * 4];
    for y in 0..nh as usize {
        let (y0, y1) = ((2 * y).min(h - 1), (2 * y + 1).min(h - 1));
        for x in 0..nw as usize {
            let (x0, x1) = ((2 * x).min(w - 1), (2 * x + 1).min(w - 1));
            for c in 0..4 {
                let at = |x: usize, y: usize| u32::from(src[(y * w + x) * 4 + c]);
                let sum = at(x0, y0) + at(x1, y0) + at(x0, y1) + at(x1, y1);
                out[(y * nw as usize + x) * 4 + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    out.into_boxed_slice()
}

/// Multiplies each pixel's colors by its alpha, rounding to nearest.
pub fn premultiply(pixels: &mut [u8]) {
    for p in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        if a == 255 {
            continue;
        }
        for c in &mut p[..3] {
            let v = u32::from(*c) * a + 128;
            *c = ((v + (v >> 8)) >> 8) as u8;
        }
    }
}

/// Encodes linear colors as sRGB, in place.
fn encode_srgb(pixels: &mut [u8]) {
    static TABLE: OnceLock<[u8; 256]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let l = i as f32 / 255.0;
            let s = if l <= 0.003_130_8 {
                12.92 * l
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            };
            (s * 255.0 + 0.5) as u8
        })
    });
    for p in pixels.as_chunks_mut::<4>().0 {
        for c in &mut p[..3] {
            *c = table[*c as usize];
        }
    }
}

fn decode_png(bytes: &[u8]) -> Result<Image, Error> {
    let bad = |_| Error::Malformed("PNG");
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(bad)?;
    let (width, height) = {
        let info = reader.info();
        (info.width, info.height)
    };
    check(width, height)?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or(Error::Size(width, height))?];
    let frame = reader.next_frame(&mut buf).map_err(bad)?;
    let (w, h) = (frame.width as usize, frame.height as usize);
    let src = &buf[..frame.buffer_size()];
    let line = frame.line_size;
    let mut out = Vec::with_capacity(w * h * 4);
    for row in src.chunks(line).take(h) {
        match frame.color_type {
            png::ColorType::Rgba => out.extend_from_slice(&row[..w * 4]),
            png::ColorType::Rgb => {
                for p in row[..w * 3].as_chunks::<3>().0 {
                    out.extend_from_slice(&[p[0], p[1], p[2], 255]);
                }
            }
            png::ColorType::GrayscaleAlpha => {
                for p in row[..w * 2].as_chunks::<2>().0 {
                    out.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
                }
            }
            png::ColorType::Grayscale => {
                for &g in &row[..w] {
                    out.extend_from_slice(&[g, g, g, 255]);
                }
            }
            png::ColorType::Indexed => return Err(Error::Unsupported("PNG palette left unexpanded")),
        }
    }
    Image::from_rgba8(frame.width, frame.height, out)
}

impl PartialEq for Image {
    fn eq(&self, other: &Image) -> bool {
        self.id == other.id
    }
}

impl Eq for Image {}

impl Hash for Image {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Image")
            .field("id", &self.id)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format())
            .finish()
    }
}

/// Little-endian readers over a file's bytes, failing as malformed past its end.
struct Bytes<'a> {
    bytes: &'a [u8],
    what: &'static str,
}

impl<'a> Bytes<'a> {
    fn new(bytes: &'a [u8], what: &'static str) -> Bytes<'a> {
        Bytes { bytes, what }
    }

    fn slice(&self, at: usize, len: usize) -> Result<&'a [u8], Error> {
        at.checked_add(len)
            .and_then(|end| self.bytes.get(at..end))
            .ok_or(Error::Malformed(self.what))
    }

    fn u8(&self, at: usize) -> Result<u8, Error> {
        Ok(self.slice(at, 1)?[0])
    }

    fn u16(&self, at: usize) -> Result<u16, Error> {
        let b = self.slice(at, 2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&self, at: usize) -> Result<u32, Error> {
        let b = self.slice(at, 4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i32(&self, at: usize) -> Result<i32, Error> {
        Ok(self.u32(at)? as i32)
    }

    fn u64(&self, at: usize) -> Result<u64, Error> {
        let b = self.slice(at, 8)?;
        Ok(u64::from_le_bytes(b.try_into().expect("8 bytes")))
    }
}

/// A channel `mask` picks out of a pixel, scaled to 8 bits; 255 for an empty mask when `or` is 255.
fn masked(pixel: u32, mask: u32, or: u8) -> u8 {
    if mask == 0 {
        return or;
    }
    let shift = mask.trailing_zeros();
    let bits = (mask >> shift).count_ones();
    let v = (pixel & mask) >> shift;
    if bits >= 8 {
        (v >> (bits - 8)) as u8
    } else {
        // Scaled so the largest value is 255.
        ((v * 255 + ((1 << bits) - 1) / 2) / ((1 << bits) - 1)) as u8
    }
}

#[cfg(test)]
mod tests;
