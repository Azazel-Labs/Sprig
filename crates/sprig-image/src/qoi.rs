//! QOI, the Quite OK Image format.

use crate::{Bytes, Error, Image};

pub(crate) fn decode(bytes: &[u8]) -> Result<Image, Error> {
    let r = Bytes::new(bytes, "QOI");
    let be = |at| -> Result<u32, Error> { Ok(r.u32(at)?.swap_bytes()) };
    let (width, height) = (be(4)?, be(8)?);
    crate::check(width, height)?;
    let n = width as usize * height as usize;
    let data = bytes.get(14..).ok_or(Error::Malformed("QOI"))?;
    let mut out = Vec::with_capacity(n * 4);
    let mut seen = [[0u8; 4]; 64];
    let mut px = [0u8, 0, 0, 255];
    let mut at = 0;
    let byte = |at: usize| data.get(at).copied().ok_or(Error::Malformed("QOI"));
    while out.len() < n * 4 {
        let b = byte(at)?;
        at += 1;
        let mut run = 1;
        match b {
            0xfe => {
                px[..3].copy_from_slice(data.get(at..at + 3).ok_or(Error::Malformed("QOI"))?);
                at += 3;
            }
            0xff => {
                px.copy_from_slice(data.get(at..at + 4).ok_or(Error::Malformed("QOI"))?);
                at += 4;
            }
            _ => match b >> 6 {
                0 => px = seen[b as usize & 63],
                1 => {
                    px[0] = px[0].wrapping_add((b >> 4 & 3).wrapping_sub(2));
                    px[1] = px[1].wrapping_add((b >> 2 & 3).wrapping_sub(2));
                    px[2] = px[2].wrapping_add((b & 3).wrapping_sub(2));
                }
                2 => {
                    let dg = (b & 63).wrapping_sub(32);
                    let b2 = byte(at)?;
                    at += 1;
                    px[0] = px[0].wrapping_add(dg.wrapping_sub(8).wrapping_add(b2 >> 4));
                    px[1] = px[1].wrapping_add(dg);
                    px[2] = px[2].wrapping_add(dg.wrapping_sub(8).wrapping_add(b2 & 15));
                }
                _ => run = (b & 63) as usize + 1,
            },
        }
        let hash = (px[0] as usize * 3 + px[1] as usize * 5 + px[2] as usize * 7 + px[3] as usize * 11) % 64;
        seen[hash] = px;
        for _ in 0..run.min(n - out.len() / 4) {
            out.extend_from_slice(&px);
        }
    }
    Image::from_rgba8(width, height, out)
}
