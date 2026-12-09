//! KTX2: uncompressed 8-bit pixels or BC1 to BC7 blocks, with their mip levels, not supercompressed. Of an array
//! or a cube map, the first image.

use crate::{Bytes, Error, Format, Image};

/// What a KTX2's pixels are, by their Vulkan format.
enum Pixels {
    Blocks(Format),
    /// 8-bit channels: how many, and whether they're blue, green, red.
    Bytes(usize, bool),
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Image, Error> {
    let r = Bytes::new(bytes, "KTX2");
    if r.slice(0, 12)? != b"\xabKTX 20\xbb\r\n\x1a\n" {
        return Err(Error::Malformed("KTX2 identifier"));
    }
    let vk_format = r.u32(12)?;
    let (width, height) = (r.u32(20)?, r.u32(24)?.max(1));
    if r.u32(28)? > 1 {
        return Err(Error::Unsupported("3D KTX2"));
    }
    crate::check(width, height)?;
    let levels = r.u32(40)?.max(1);
    match r.u32(44)? {
        0 => {}
        1 => return Err(Error::Unsupported("Basis Universal KTX2")),
        2 => return Err(Error::Unsupported("zstd-supercompressed KTX2")),
        _ => return Err(Error::Unsupported("supercompressed KTX2")),
    }
    // The data format descriptor's first block: its transfer function (2 for sRGB) and flags (bit 0:
    // premultiplied alpha).
    let dfd = r.u32(48)? as usize;
    let (transfer, flags) = (r.u8(dfd + 14).unwrap_or(2), r.u8(dfd + 15).unwrap_or(0));
    let premultiplied = flags & 1 != 0;
    let srgb_format = matches!(vk_format, 43 | 50 | 29 | 36 | 132 | 134 | 136 | 138 | 146);
    let linear = transfer == 1 && !srgb_format && !matches!(vk_format, 9 | 16 | 139 | 141);
    let pixels = match vk_format {
        9 | 15 => Pixels::Bytes(1, false),
        16 | 22 => Pixels::Bytes(2, false),
        23 | 29 => Pixels::Bytes(3, false),
        30 | 36 => Pixels::Bytes(3, true),
        37 | 43 => Pixels::Bytes(4, false),
        44 | 50 => Pixels::Bytes(4, true),
        131 | 132 => Pixels::Blocks(Format::Bc1Opaque),
        133 | 134 => Pixels::Blocks(Format::Bc1),
        135 | 136 => Pixels::Blocks(Format::Bc2),
        137 | 138 => Pixels::Blocks(Format::Bc3),
        139 => Pixels::Blocks(Format::Bc4),
        141 => Pixels::Blocks(Format::Bc5),
        145 | 146 => Pixels::Blocks(Format::Bc7),
        0 => return Err(Error::Unsupported("KTX2 of no Vulkan format")),
        140 | 142 => return Err(Error::Unsupported("signed BC4 or BC5 KTX2")),
        143 | 144 => return Err(Error::Unsupported("BC6H KTX2")),
        _ => return Err(Error::Unsupported("KTX2 of that Vulkan format")),
    };
    // The level index follows the 80-byte header: each level's offset, length and uncompressed length.
    let level = |i: u32| -> Result<&[u8], Error> {
        let at = 80 + i as usize * 24;
        let (offset, len) = (r.u64(at)?, r.u64(at + 8)?);
        let (offset, len) = (
            usize::try_from(offset).map_err(|_| Error::Malformed("KTX2 level offset"))?,
            usize::try_from(len).map_err(|_| Error::Malformed("KTX2 level length"))?,
        );
        r.slice(offset, len)
    };
    let count = levels.min(crate::chain(width, height) as u32);
    match pixels {
        Pixels::Blocks(format) => {
            let mut out = Vec::new();
            for i in 0..count {
                let (w, h) = crate::size_at(width, height, i);
                let n = format.level_bytes(w, h);
                let data = level(i)?;
                // A level holds each layer's faces in turn: the first is the image.
                if data.len() < n {
                    return Err(Error::Malformed("KTX2 level shorter than its size"));
                }
                out.push(data[..n].to_vec());
            }
            Image::blocks(width, height, format, out, premultiplied, linear)
        }
        Pixels::Bytes(n, bgr) => {
            let (w, h) = (width as usize, height as usize);
            let data = level(0)?;
            // Rows are packed: a KTX2 level's rows have no padding.
            let src = data
                .get(..w * h * n)
                .ok_or(Error::Malformed("KTX2 level shorter than its size"))?;
            let mut out = Vec::with_capacity(w * h * 4);
            for p in src.chunks_exact(n) {
                let px = match n {
                    1 => [p[0], p[0], p[0], 255],
                    2 => [p[0], p[1], 0, 255],
                    3 => [p[0], p[1], p[2], 255],
                    _ => [p[0], p[1], p[2], p[3]],
                };
                out.extend_from_slice(&if bgr { [px[2], px[1], px[0], px[3]] } else { px });
            }
            if linear {
                crate::encode_srgb(&mut out);
            }
            if premultiplied {
                Image::from_premultiplied_rgba8(width, height, out)
            } else {
                Image::from_rgba8(width, height, out)
            }
        }
    }
}
