//! TGA: true-color, gray or color-mapped pixels, raw or run-length encoded.

use crate::{Bytes, Error, Image};

pub(crate) fn decode(bytes: &[u8]) -> Result<Image, Error> {
    let r = Bytes::new(bytes, "TGA");
    let id_len = r.u8(0)? as usize;
    let map_type = r.u8(1)?;
    let kind = r.u8(2)?;
    let (map_first, map_len, map_bits) = (r.u16(3)? as usize, r.u16(5)? as usize, r.u8(7)?);
    let (w, h) = (u32::from(r.u16(12)?), u32::from(r.u16(14)?));
    let bpp = r.u8(16)?;
    let descriptor = r.u8(17)?;
    let rle = kind & 8 != 0;
    let base = kind & !8;
    let plausible = map_type <= 1
        && matches!(base, 1..=3)
        && matches!(bpp, 8 | 15 | 16 | 24 | 32)
        && (base != 1 || (map_type == 1 && bpp == 8));
    if !plausible {
        return Err(Error::Unsupported("a file that isn't PNG, QOI, BMP, TGA, DDS or KTX2"));
    }
    crate::check(w, h)?;
    let mut at = 18 + id_len;
    // The color map, if any, converted to RGBA once.
    let mut map = Vec::new();
    if map_type == 1 {
        let n = map_bits.div_ceil(8) as usize;
        for i in 0..map_len {
            map.push(color(r.slice(at + i * n, n)?, map_bits)?);
        }
        at += map_len * n;
    }
    let n = bpp.div_ceil(8) as usize;
    let pixel = |p: &[u8]| -> Result<[u8; 4], Error> {
        match base {
            1 => {
                let i = (p[0] as usize).wrapping_sub(map_first);
                Ok(map.get(i).copied().unwrap_or([0, 0, 0, 255]))
            }
            3 => Ok([p[0], p[0], p[0], if n == 2 { p[1] } else { 255 }]),
            _ => {
                let mut c = color(p, bpp)?;
                // A 16-bit pixel's top bit is alpha only when the descriptor gives it alpha bits.
                if bpp == 16 && descriptor & 15 == 0 {
                    c[3] = 255;
                }
                Ok(c)
            }
        }
    };
    let count = w as usize * h as usize;
    let mut px = Vec::with_capacity(count);
    while px.len() < count {
        if rle {
            let head = r.u8(at)?;
            at += 1;
            let run = (head & 127) as usize + 1;
            if head & 128 != 0 {
                let p = pixel(r.slice(at, n)?)?;
                at += n;
                px.extend(std::iter::repeat_n(p, run.min(count - px.len())));
            } else {
                for _ in 0..run.min(count - px.len()) {
                    px.push(pixel(r.slice(at, n)?)?);
                    at += n;
                }
            }
        } else {
            px.push(pixel(r.slice(at, n)?)?);
            at += n;
        }
    }
    let (top, right) = (descriptor & 0x20 != 0, descriptor & 0x10 != 0);
    let (wu, hu) = (w as usize, h as usize);
    let mut out = vec![0u8; count * 4];
    for y in 0..hu {
        for x in 0..wu {
            let sy = if top { y } else { hu - 1 - y };
            let sx = if right { wu - 1 - x } else { x };
            out[(y * wu + x) * 4..][..4].copy_from_slice(&px[sy * wu + sx]);
        }
    }
    Image::from_rgba8(w, h, out)
}

/// A TGA color, stored blue first: 15 or 16 bits (5 a channel, and a bit of alpha for 16), 24, or 32 bits.
fn color(p: &[u8], bits: u8) -> Result<[u8; 4], Error> {
    Ok(match bits {
        15 | 16 => {
            let v = u16::from_le_bytes([p[0], p[1]]);
            let c = |s: u16| {
                let c = (v >> s & 31) as u8;
                c << 3 | c >> 2
            };
            let a = if bits == 16 && v & 0x8000 == 0 { 0 } else { 255 };
            [c(10), c(5), c(0), a]
        }
        24 => [p[2], p[1], p[0], 255],
        32 => [p[2], p[1], p[0], p[3]],
        8 => [p[0], p[0], p[0], 255],
        _ => return Err(Error::Unsupported("TGA color of that depth")),
    })
}
