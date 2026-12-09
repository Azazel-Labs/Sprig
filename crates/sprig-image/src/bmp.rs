//! BMP: uncompressed, palette or bit-field pixels, bottom-up or top-down.

use crate::{Bytes, Error, Image, masked};

pub(crate) fn decode(bytes: &[u8]) -> Result<Image, Error> {
    let r = Bytes::new(bytes, "BMP");
    let data_at = r.u32(10)? as usize;
    let header = r.u32(14)? as usize;
    if header < 40 {
        return Err(Error::Unsupported("BMP with an OS/2 header"));
    }
    let width = r.i32(18)?;
    let height = r.i32(22)?;
    let bpp = r.u16(28)?;
    let compression = r.u32(30)?;
    let colors_used = r.u32(46)?;
    let top_down = height < 0;
    let (w, h) = (width.unsigned_abs(), height.unsigned_abs());
    crate::check(w, h)?;
    if width < 0 {
        return Err(Error::Malformed("BMP of negative width"));
    }
    // Bit fields: after a 40-byte header for BI_BITFIELDS, inside a longer one.
    let (mut masks, mut alpha) = match bpp {
        16 => ([0x7c00, 0x03e0, 0x001f], 0),
        _ => ([0x00ff_0000, 0x0000_ff00, 0x0000_00ff], 0),
    };
    match compression {
        0 => {}
        3 | 6 => {
            let at = 14 + 40;
            masks = [r.u32(at)?, r.u32(at + 4)?, r.u32(at + 8)?];
            if compression == 6 || header >= 56 {
                alpha = r.u32(at + 12)?;
            }
        }
        1 | 2 => return Err(Error::Unsupported("run-length encoded BMP")),
        _ => return Err(Error::Unsupported("compressed BMP")),
    }
    let palette_at = 14 + header + if compression == 3 && header == 40 { 12 } else { 0 };
    let entries = if colors_used == 0 && bpp <= 8 {
        1 << bpp
    } else {
        colors_used as usize
    };
    let palette = |i: usize| -> Result<[u8; 4], Error> {
        if i >= entries {
            return Ok([0, 0, 0, 255]);
        }
        let p = r.slice(palette_at + i * 4, 4)?;
        Ok([p[2], p[1], p[0], 255])
    };
    let stride = (w as usize * bpp as usize).div_ceil(32) * 4;
    let mut out = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h as usize {
        let src_row = if top_down { y } else { h as usize - 1 - y };
        let row = r.slice(data_at + src_row * stride, stride)?;
        for x in 0..w as usize {
            let px = match bpp {
                1 | 2 | 4 | 8 => {
                    let bits = bpp as usize;
                    let bit = x * bits;
                    let i = (row[bit / 8] >> (8 - bits - bit % 8)) & ((1 << bits) - 1) as u8;
                    palette(i as usize)?
                }
                16 | 24 | 32 => {
                    let n = bpp as usize / 8;
                    let mut v = 0u32;
                    for (k, &b) in row[x * n..x * n + n].iter().enumerate() {
                        v |= u32::from(b) << (8 * k);
                    }
                    if bpp == 24 {
                        [(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]
                    } else {
                        [
                            masked(v, masks[0], 0),
                            masked(v, masks[1], 0),
                            masked(v, masks[2], 0),
                            masked(v, alpha, 255),
                        ]
                    }
                }
                _ => return Err(Error::Unsupported("BMP of that bit depth")),
            };
            out[(y * w as usize + x) * 4..][..4].copy_from_slice(&px);
        }
    }
    Image::from_rgba8(w, h, out)
}
