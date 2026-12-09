//! BC1 to BC7 blocks decoded to straight RGBA8, as GPUs decode them.

use crate::Format;

/// Decodes a `width` by `height` level of `format` blocks into straight-alpha RGBA8 (`width * height * 4`
/// bytes in `out`, rows top to bottom). `blocks` holds [`Format::level_bytes`] of them, a row of blocks at a
/// time.
pub fn decode_blocks(format: Format, blocks: &[u8], width: u32, height: u32, out: &mut [u8]) {
    let (w, h) = (width as usize, height as usize);
    let bw = w.div_ceil(4);
    let size = format.block_bytes();
    let mut texels = [[0u8; 4]; 16];
    for (i, block) in blocks.chunks_exact(size).enumerate().take(bw * h.div_ceil(4)) {
        match format {
            Format::Bc1 => color_block(block, &mut texels, Colors::Punch),
            Format::Bc1Opaque => color_block(block, &mut texels, Colors::Opaque),
            Format::Bc2 => {
                color_block(&block[8..], &mut texels, Colors::Four);
                for (k, t) in texels.iter_mut().enumerate() {
                    let nibble = (block[k / 2] >> (4 * (k % 2))) & 15;
                    t[3] = nibble * 17;
                }
            }
            Format::Bc3 => {
                color_block(&block[8..], &mut texels, Colors::Four);
                let mut a = [0u8; 16];
                channel_block(block, &mut a);
                for (t, a) in texels.iter_mut().zip(a) {
                    t[3] = a;
                }
            }
            Format::Bc4 => {
                let mut r = [0u8; 16];
                channel_block(block, &mut r);
                for (t, r) in texels.iter_mut().zip(r) {
                    *t = [r, r, r, 255];
                }
            }
            Format::Bc5 => {
                let (mut r, mut g) = ([0u8; 16], [0u8; 16]);
                channel_block(block, &mut r);
                channel_block(&block[8..], &mut g);
                for k in 0..16 {
                    texels[k] = [r[k], g[k], 0, 255];
                }
            }
            Format::Bc7 => bc7_block(block, &mut texels),
        }
        let (bx, by) = (i % bw * 4, i / bw * 4);
        for (k, t) in texels.iter().enumerate() {
            let (x, y) = (bx + k % 4, by + k / 4);
            if x < w && y < h {
                let at = (y * w + x) * 4;
                out[at..at + 4].copy_from_slice(t);
            }
        }
    }
}

/// A 5- or 6-bit channel widened to 8 bits by repeating its top bits.
fn widen(v: u32, bits: u32) -> u32 {
    (v << (8 - bits)) | (v >> (2 * bits - 8))
}

fn rgb565(c: u16) -> [u32; 3] {
    let c = u32::from(c);
    [widen(c >> 11, 5), widen((c >> 5) & 63, 6), widen(c & 31, 5)]
}

/// How a color block whose first endpoint isn't greater than its second is read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Colors {
    /// Three colors and transparent black (BC1).
    Punch,
    /// Three colors and opaque black (BC1 without alpha).
    Opaque,
    /// Four colors all the same (BC2 and BC3, whose alpha is apart).
    Four,
}

/// A BC1 color block: four colors from two endpoints, or (when the first isn't greater, outside BC2 and BC3)
/// three and black.
fn color_block(b: &[u8], out: &mut [[u8; 4]; 16], mode: Colors) {
    let c0 = u16::from_le_bytes([b[0], b[1]]);
    let c1 = u16::from_le_bytes([b[2], b[3]]);
    let (e0, e1) = (rgb565(c0), rgb565(c1));
    let four = c0 > c1 || mode == Colors::Four;
    let mut palette = [[0u8; 4]; 4];
    for k in 0..3 {
        palette[0][k] = e0[k] as u8;
        palette[1][k] = e1[k] as u8;
        if four {
            palette[2][k] = ((2 * e0[k] + e1[k]) / 3) as u8;
            palette[3][k] = ((e0[k] + 2 * e1[k]) / 3) as u8;
        } else {
            palette[2][k] = ((e0[k] + e1[k]) / 2) as u8;
        }
    }
    palette[0][3] = 255;
    palette[1][3] = 255;
    palette[2][3] = 255;
    palette[3][3] = if four || mode == Colors::Opaque { 255 } else { 0 };
    let bits = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    for (k, t) in out.iter_mut().enumerate() {
        *t = palette[(bits >> (2 * k) & 3) as usize];
    }
}

/// A BC3 alpha or BC4 channel block: eight values from two endpoints, or six and 0 and 255.
fn channel_block(b: &[u8], out: &mut [u8; 16]) {
    let (a0, a1) = (u32::from(b[0]), u32::from(b[1]));
    let mut palette = [0u32; 8];
    palette[0] = a0;
    palette[1] = a1;
    if a0 > a1 {
        for i in 1..7 {
            palette[i as usize + 1] = ((7 - i) * a0 + i * a1) / 7;
        }
    } else {
        for i in 1..5 {
            palette[i as usize + 1] = ((5 - i) * a0 + i * a1) / 5;
        }
        palette[6] = 0;
        palette[7] = 255;
    }
    let mut bits = 0u64;
    for (k, &v) in b[2..8].iter().enumerate() {
        bits |= u64::from(v) << (8 * k);
    }
    for (k, t) in out.iter_mut().enumerate() {
        *t = palette[(bits >> (3 * k) & 7) as usize] as u8;
    }
}

/// Reads a BC7 block's fields, lowest bit first.
struct Bits {
    v: u128,
    at: u32,
}

impl Bits {
    fn take(&mut self, n: u32) -> u32 {
        let v = (self.v >> self.at) as u32 & ((1u64 << n) - 1) as u32;
        self.at += n;
        v
    }
}

/// Each BC7 mode's subsets, partition bits, rotation bits, index selection bit, color bits, alpha bits, endpoint
/// p-bits, shared p-bits, and its two index sets' bits.
const MODES: [[u32; 10]; 8] = [
    [3, 4, 0, 0, 4, 0, 1, 0, 3, 0],
    [2, 6, 0, 0, 6, 0, 0, 1, 3, 0],
    [3, 6, 0, 0, 5, 0, 0, 0, 2, 0],
    [2, 6, 0, 0, 7, 0, 1, 0, 2, 0],
    [1, 0, 2, 1, 5, 6, 0, 0, 2, 3],
    [1, 0, 2, 0, 7, 8, 0, 0, 2, 2],
    [1, 0, 0, 0, 7, 7, 1, 0, 4, 0],
    [2, 6, 0, 0, 5, 5, 1, 0, 2, 0],
];

const WEIGHTS2: [u32; 4] = [0, 21, 43, 64];
const WEIGHTS3: [u32; 8] = [0, 9, 18, 27, 37, 46, 55, 64];
const WEIGHTS4: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

fn weights(bits: u32) -> &'static [u32] {
    match bits {
        2 => &WEIGHTS2,
        3 => &WEIGHTS3,
        _ => &WEIGHTS4,
    }
}

/// Each two-subset partition's subset of each texel, a bit each, texel 0 lowest.
const PARTITIONS2: [u16; 64] = [
    0xcccc, 0x8888, 0xeeee, 0xecc8, 0xc880, 0xfeec, 0xfec8, 0xec80, 0xc800, 0xffec, 0xfe80, 0xe800, 0xffe8, 0xff00,
    0xfff0, 0xf000, 0xf710, 0x008e, 0x7100, 0x08ce, 0x008c, 0x7310, 0x3100, 0x8cce, 0x088c, 0x3110, 0x6666, 0x366c,
    0x17e8, 0x0ff0, 0x718e, 0x399c, 0xaaaa, 0xf0f0, 0x5a5a, 0x33cc, 0x3c3c, 0x55aa, 0x9696, 0xa55a, 0x73ce, 0x13c8,
    0x324c, 0x3bdc, 0x6996, 0xc33c, 0x9966, 0x0660, 0x0272, 0x04e4, 0x4e40, 0x2720, 0xc936, 0x936c, 0x39c6, 0x639c,
    0x9336, 0x9cc6, 0x817e, 0xe718, 0xccf0, 0x0fcc, 0x7744, 0xee22,
];

/// Each three-subset partition's subset of each texel, two bits each, texel 0 lowest.
const PARTITIONS3: [u32; 64] = {
    const ROWS: [[u8; 16]; 64] = [
        [0, 0, 1, 1, 0, 0, 1, 1, 0, 2, 2, 1, 2, 2, 2, 2],
        [0, 0, 0, 1, 0, 0, 1, 1, 2, 2, 1, 1, 2, 2, 2, 1],
        [0, 0, 0, 0, 2, 0, 0, 1, 2, 2, 1, 1, 2, 2, 1, 1],
        [0, 2, 2, 2, 0, 0, 2, 2, 0, 0, 1, 1, 0, 1, 1, 1],
        [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 1, 1, 2, 2],
        [0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 2, 2, 0, 0, 2, 2],
        [0, 0, 2, 2, 0, 0, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1],
        [0, 0, 1, 1, 0, 0, 1, 1, 2, 2, 1, 1, 2, 2, 1, 1],
        [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2],
        [0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2],
        [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2],
        [0, 0, 1, 2, 0, 0, 1, 2, 0, 0, 1, 2, 0, 0, 1, 2],
        [0, 1, 1, 2, 0, 1, 1, 2, 0, 1, 1, 2, 0, 1, 1, 2],
        [0, 1, 2, 2, 0, 1, 2, 2, 0, 1, 2, 2, 0, 1, 2, 2],
        [0, 0, 1, 1, 0, 1, 1, 2, 1, 1, 2, 2, 1, 2, 2, 2],
        [0, 0, 1, 1, 2, 0, 0, 1, 2, 2, 0, 0, 2, 2, 2, 0],
        [0, 0, 0, 1, 0, 0, 1, 1, 0, 1, 1, 2, 1, 1, 2, 2],
        [0, 1, 1, 1, 0, 0, 1, 1, 2, 0, 0, 1, 2, 2, 0, 0],
        [0, 0, 0, 0, 1, 1, 2, 2, 1, 1, 2, 2, 1, 1, 2, 2],
        [0, 0, 2, 2, 0, 0, 2, 2, 0, 0, 2, 2, 1, 1, 1, 1],
        [0, 1, 1, 1, 0, 1, 1, 1, 0, 2, 2, 2, 0, 2, 2, 2],
        [0, 0, 0, 1, 0, 0, 0, 1, 2, 2, 2, 1, 2, 2, 2, 1],
        [0, 0, 0, 0, 0, 0, 1, 1, 0, 1, 2, 2, 0, 1, 2, 2],
        [0, 0, 0, 0, 1, 1, 0, 0, 2, 2, 1, 0, 2, 2, 1, 0],
        [0, 1, 2, 2, 0, 1, 2, 2, 0, 0, 1, 1, 0, 0, 0, 0],
        [0, 0, 1, 2, 0, 0, 1, 2, 1, 1, 2, 2, 2, 2, 2, 2],
        [0, 1, 1, 0, 1, 2, 2, 1, 1, 2, 2, 1, 0, 1, 1, 0],
        [0, 0, 0, 0, 0, 1, 1, 0, 1, 2, 2, 1, 1, 2, 2, 1],
        [0, 0, 2, 2, 1, 1, 0, 2, 1, 1, 0, 2, 0, 0, 2, 2],
        [0, 1, 1, 0, 0, 1, 1, 0, 2, 0, 0, 2, 2, 2, 2, 2],
        [0, 0, 1, 1, 0, 1, 2, 2, 0, 1, 2, 2, 0, 0, 1, 1],
        [0, 0, 0, 0, 2, 0, 0, 0, 2, 2, 1, 1, 2, 2, 2, 1],
        [0, 0, 0, 0, 0, 0, 0, 2, 1, 1, 2, 2, 1, 2, 2, 2],
        [0, 2, 2, 2, 0, 0, 2, 2, 0, 0, 1, 2, 0, 0, 1, 1],
        [0, 0, 1, 1, 0, 0, 1, 2, 0, 0, 2, 2, 0, 2, 2, 2],
        [0, 1, 2, 0, 0, 1, 2, 0, 0, 1, 2, 0, 0, 1, 2, 0],
        [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 0, 0, 0, 0],
        [0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2, 0],
        [0, 1, 2, 0, 2, 0, 1, 2, 1, 2, 0, 1, 0, 1, 2, 0],
        [0, 0, 1, 1, 2, 2, 0, 0, 1, 1, 2, 2, 0, 0, 1, 1],
        [0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 0, 0, 0, 0, 1, 1],
        [0, 1, 0, 1, 0, 1, 0, 1, 2, 2, 2, 2, 2, 2, 2, 2],
        [0, 0, 0, 0, 0, 0, 0, 0, 2, 1, 2, 1, 2, 1, 2, 1],
        [0, 0, 2, 2, 1, 1, 2, 2, 0, 0, 2, 2, 1, 1, 2, 2],
        [0, 0, 2, 2, 0, 0, 1, 1, 0, 0, 2, 2, 0, 0, 1, 1],
        [0, 2, 2, 0, 1, 2, 2, 1, 0, 2, 2, 0, 1, 2, 2, 1],
        [0, 1, 0, 1, 2, 2, 2, 2, 2, 2, 2, 2, 0, 1, 0, 1],
        [0, 0, 0, 0, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1],
        [0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 2, 2, 2, 2],
        [0, 2, 2, 2, 0, 1, 1, 1, 0, 2, 2, 2, 0, 1, 1, 1],
        [0, 0, 0, 2, 1, 1, 1, 2, 0, 0, 0, 2, 1, 1, 1, 2],
        [0, 0, 0, 0, 2, 1, 1, 2, 2, 1, 1, 2, 2, 1, 1, 2],
        [0, 2, 2, 2, 0, 1, 1, 1, 0, 1, 1, 1, 0, 2, 2, 2],
        [0, 0, 0, 2, 1, 1, 1, 2, 1, 1, 1, 2, 0, 0, 0, 2],
        [0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 2, 2, 2, 2],
        [0, 0, 0, 0, 0, 0, 0, 0, 2, 1, 1, 2, 2, 1, 1, 2],
        [0, 1, 1, 0, 0, 1, 1, 0, 2, 2, 2, 2, 2, 2, 2, 2],
        [0, 0, 2, 2, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 2, 2],
        [0, 0, 2, 2, 1, 1, 2, 2, 1, 1, 2, 2, 0, 0, 2, 2],
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 1, 1, 2],
        [0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1],
        [0, 2, 2, 2, 1, 2, 2, 2, 0, 2, 2, 2, 1, 2, 2, 2],
        [0, 1, 0, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2],
        [0, 1, 1, 1, 2, 0, 1, 1, 2, 2, 0, 1, 2, 2, 2, 0],
    ];
    let mut out = [0u32; 64];
    let mut p = 0;
    while p < 64 {
        let mut k = 0;
        while k < 16 {
            out[p] |= (ROWS[p][k] as u32) << (2 * k);
            k += 1;
        }
        p += 1;
    }
    out
};

/// The texel whose index has a bit less, for the second subset of each two-subset partition.
const ANCHORS2: [u8; 64] = [
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 2, 8, 2, 2, 8, 8, 15, 2, 8, 2, 2, 8, 8, 2, 2,
    15, 15, 6, 8, 2, 8, 15, 15, 2, 8, 2, 2, 2, 15, 15, 6, 6, 2, 6, 8, 15, 15, 2, 2, 15, 15, 15, 15, 15, 2, 2, 15,
];

/// The same, for the second subset of each three-subset partition.
const ANCHORS3A: [u8; 64] = [
    3, 3, 15, 15, 8, 3, 15, 15, 8, 8, 6, 6, 6, 5, 3, 3, 3, 3, 8, 15, 3, 3, 6, 10, 5, 8, 8, 6, 8, 5, 15, 15, 8, 15, 3,
    5, 6, 10, 8, 15, 15, 3, 15, 5, 15, 15, 15, 15, 3, 15, 5, 5, 5, 8, 5, 10, 5, 10, 8, 13, 15, 12, 3, 3,
];

/// And for the third.
const ANCHORS3B: [u8; 64] = [
    15, 8, 8, 3, 15, 15, 3, 8, 15, 15, 15, 15, 15, 15, 15, 8, 15, 8, 15, 3, 15, 8, 15, 8, 3, 15, 6, 10, 15, 15, 10, 8,
    15, 3, 15, 10, 10, 8, 9, 10, 6, 15, 8, 15, 3, 6, 6, 8, 15, 3, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 3, 15, 15, 8,
];

fn bc7_block(b: &[u8], out: &mut [[u8; 4]; 16]) {
    let mut bits = Bits {
        v: u128::from_le_bytes(b.try_into().expect("a 16-byte block")),
        at: 0,
    };
    let Some(mode) = (0..8).find(|_| bits.take(1) == 1) else {
        // No mode: a reserved block, transparent black.
        *out = [[0; 4]; 16];
        return;
    };
    let [ns, pb, rb, isb, cb, ab, epb, spb, ib, ib2] = MODES[mode];
    let partition = bits.take(pb) as usize;
    let rotation = bits.take(rb);
    let selection = bits.take(isb);
    let n = 2 * ns as usize;
    let mut ends = [[0u32; 4]; 6];
    for c in 0..3 {
        for e in ends.iter_mut().take(n) {
            e[c] = bits.take(cb);
        }
    }
    for e in ends.iter_mut().take(n) {
        e[3] = if ab > 0 { bits.take(ab) } else { 255 };
    }
    // P-bits: one an endpoint, or one a subset shared by its two.
    let (mut cbits, mut abits) = (cb, ab);
    if epb == 1 || spb == 1 {
        let mut p = [0u32; 6];
        if epb == 1 {
            for v in p.iter_mut().take(n) {
                *v = bits.take(1);
            }
        } else {
            for s in 0..ns as usize {
                let v = bits.take(1);
                p[2 * s] = v;
                p[2 * s + 1] = v;
            }
        }
        for (e, p) in ends.iter_mut().zip(p).take(n) {
            for c in &mut e[..3] {
                *c = *c << 1 | p;
            }
            if ab > 0 {
                e[3] = e[3] << 1 | p;
            }
        }
        cbits += 1;
        if ab > 0 {
            abits += 1;
        }
    }
    for e in ends.iter_mut().take(n) {
        for c in &mut e[..3] {
            *c = widen(*c, cbits);
        }
        if ab > 0 {
            e[3] = widen(e[3], abits);
        }
    }
    let subset = |k: usize| -> usize {
        match ns {
            2 => (PARTITIONS2[partition] >> k & 1) as usize,
            3 => (PARTITIONS3[partition] >> (2 * k) & 3) as usize,
            _ => 0,
        }
    };
    let anchor = |k: usize| -> bool {
        k == 0
            || match ns {
                2 => k == ANCHORS2[partition] as usize,
                3 => k == ANCHORS3A[partition] as usize || k == ANCHORS3B[partition] as usize,
                _ => false,
            }
    };
    let mut primary = [0u32; 16];
    for (k, i) in primary.iter_mut().enumerate() {
        *i = bits.take(if anchor(k) { ib - 1 } else { ib });
    }
    let mut secondary = [0u32; 16];
    if ib2 > 0 {
        for (k, i) in secondary.iter_mut().enumerate() {
            *i = bits.take(if k == 0 { ib2 - 1 } else { ib2 });
        }
    }
    let mix = |a: u32, b: u32, w: u32| ((64 - w) * a + w * b + 32) >> 6;
    for (k, t) in out.iter_mut().enumerate() {
        let s = subset(k);
        let (e0, e1) = (ends[2 * s], ends[2 * s + 1]);
        let (cw, aw) = if ib2 == 0 {
            let w = weights(ib)[primary[k] as usize];
            (w, w)
        } else if selection == 0 {
            (weights(ib)[primary[k] as usize], weights(ib2)[secondary[k] as usize])
        } else {
            (weights(ib2)[secondary[k] as usize], weights(ib)[primary[k] as usize])
        };
        let mut px = [0u8; 4];
        for c in 0..3 {
            px[c] = mix(e0[c], e1[c], cw) as u8;
        }
        px[3] = if ab > 0 { mix(e0[3], e1[3], aw) as u8 } else { 255 };
        match rotation {
            1 => px.swap(0, 3),
            2 => px.swap(1, 3),
            3 => px.swap(2, 3),
            _ => {}
        }
        *t = px;
    }
}
