//! DDS: BC1 to BC7 blocks, or uncompressed pixels by their bit masks, with their mip levels. Of an array or a
//! cube map, the first image.

use crate::{Bytes, Error, Format, Image, masked};

/// What a DDS's pixels are.
enum Pixels {
    Blocks(Format, bool),
    /// 8, 16, 24 or 32 bits a pixel, each channel by its mask: red, green, blue, alpha; luminance in red.
    Masks {
        bits: u32,
        masks: [u32; 4],
        luminance: bool,
    },
}

const ALPHA_PIXELS: u32 = 0x1;
const ALPHA: u32 = 0x2;
const FOURCC: u32 = 0x4;
const LUMINANCE: u32 = 0x2_0000;

fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*s)
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Image, Error> {
    let r = Bytes::new(bytes, "DDS");
    if r.u32(4)? != 124 {
        return Err(Error::Malformed("DDS header size"));
    }
    let (height, width) = (r.u32(12)?, r.u32(16)?);
    crate::check(width, height)?;
    let mips = r.u32(28)?.max(1);
    // The pixel format, at 76.
    let pf_flags = r.u32(80)?;
    let code = r.u32(84)?;
    let mut data_at = 128;
    let pixels = if pf_flags & FOURCC != 0 {
        let blocks = |f| Ok(Pixels::Blocks(f, false));
        match code {
            c if c == fourcc(b"DXT1") => blocks(Format::Bc1),
            c if c == fourcc(b"DXT2") => Ok(Pixels::Blocks(Format::Bc2, true)),
            c if c == fourcc(b"DXT3") => blocks(Format::Bc2),
            c if c == fourcc(b"DXT4") => Ok(Pixels::Blocks(Format::Bc3, true)),
            c if c == fourcc(b"DXT5") => blocks(Format::Bc3),
            c if c == fourcc(b"ATI1") || c == fourcc(b"BC4U") => blocks(Format::Bc4),
            c if c == fourcc(b"ATI2") || c == fourcc(b"BC5U") => blocks(Format::Bc5),
            c if c == fourcc(b"DX10") => {
                data_at += 20;
                let dxgi = r.u32(128)?;
                // DDS_ALPHA_MODE_PREMULTIPLIED, in the low bits of the second misc field.
                let premultiplied = r.u32(144)? & 7 == 2;
                let masks = |m: [u32; 4]| {
                    Ok(Pixels::Masks {
                        bits: 32,
                        masks: m,
                        luminance: false,
                    })
                };
                let rgba = [0xff, 0xff00, 0xff_0000, 0xff00_0000];
                let bgra = [0xff_0000, 0xff00, 0xff, 0xff00_0000];
                match dxgi {
                    71 | 72 => Ok(Pixels::Blocks(Format::Bc1, premultiplied)),
                    74 | 75 => Ok(Pixels::Blocks(Format::Bc2, premultiplied)),
                    77 | 78 => Ok(Pixels::Blocks(Format::Bc3, premultiplied)),
                    80 => blocks(Format::Bc4),
                    83 => blocks(Format::Bc5),
                    98 | 99 => Ok(Pixels::Blocks(Format::Bc7, premultiplied)),
                    28 | 29 => masks(rgba),
                    87 | 91 => masks(bgra),
                    88 | 93 => masks([bgra[0], bgra[1], bgra[2], 0]),
                    81 | 84 => Err(Error::Unsupported("signed BC4 or BC5 DDS")),
                    94..=96 => Err(Error::Unsupported("BC6H DDS")),
                    _ => Err(Error::Unsupported("DDS of that DXGI format")),
                }
            }
            _ => Err(Error::Unsupported("DDS of that four-character code")),
        }?
    } else {
        let bits = r.u32(88)?;
        let mut masks = [r.u32(92)?, r.u32(96)?, r.u32(100)?, r.u32(104)?];
        if pf_flags & (ALPHA_PIXELS | ALPHA) == 0 {
            masks[3] = 0;
        }
        if !matches!(bits, 8 | 16 | 24 | 32) {
            return Err(Error::Unsupported("DDS of that bit depth"));
        }
        Pixels::Masks {
            bits,
            masks,
            luminance: pf_flags & LUMINANCE != 0,
        }
    };
    match pixels {
        Pixels::Blocks(format, premultiplied) => {
            let mut levels = Vec::new();
            for level in 0..mips.min(crate::chain(width, height) as u32) {
                let (w, h) = crate::size_at(width, height, level);
                let n = format.level_bytes(w, h);
                let Ok(blocks) = r.slice(data_at, n) else {
                    // A file cut short keeps the levels it has.
                    if levels.is_empty() {
                        return Err(Error::Malformed("DDS cut short"));
                    }
                    break;
                };
                levels.push(blocks.to_vec());
                data_at += n;
            }
            Image::from_blocks(width, height, format, levels, premultiplied)
        }
        Pixels::Masks { bits, masks, luminance } => {
            let n = bits as usize / 8;
            let (w, h) = (width as usize, height as usize);
            let src = r.slice(data_at, w * h * n)?;
            let mut out = Vec::with_capacity(w * h * 4);
            for p in src.chunks_exact(n) {
                let mut v = 0u32;
                for (k, &b) in p.iter().enumerate() {
                    v |= u32::from(b) << (8 * k);
                }
                let a = masked(v, masks[3], 255);
                if luminance {
                    let l = masked(v, masks[0], 0);
                    out.extend_from_slice(&[l, l, l, a]);
                } else if masks[..3] == [0, 0, 0] {
                    // Alpha alone: white, as much as its alpha.
                    out.extend_from_slice(&[255, 255, 255, a]);
                } else {
                    out.extend_from_slice(&[
                        masked(v, masks[0], 0),
                        masked(v, masks[1], 0),
                        masked(v, masks[2], 0),
                        a,
                    ]);
                }
            }
            Image::from_rgba8(width, height, out)
        }
    }
}
