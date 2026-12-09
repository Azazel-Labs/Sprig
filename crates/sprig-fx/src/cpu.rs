//! The CPU reference: draws an [`Fx`] into an image, pixel by pixel, with the shader's own math. It's what the
//! GPU is tested against, and draws what a frame looks like where there's no GPU (a test, a thumbnail).

use sprig_style::values::Color;

use crate::{Fx, shade};

/// Straight-alpha RGBA8 pixels, row after row, as Sprig's renderers give them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Image {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }
}

/// Where an [`Fx`] is drawn on its target: a shape's point `p` lands on pixel `p * scale + offset`. The scale
/// is the display's pixels per unit (2 on a 2x display); the offset, where the shapes' origin is (a canvas's
/// corner).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub offset: [f32; 2],
    pub scale: f32,
}

impl Default for Placement {
    fn default() -> Placement {
        Placement {
            offset: [0.0, 0.0],
            scale: 1.0,
        }
    }
}

/// `fx` drawn over `background` into an image of `size` pixels, straight-alpha RGBA8 as Sprig's renderers give.
/// Each shape is blended into 8 bits a channel, as into an RGBA8 target on the GPU, so shapes heaped on each
/// other round as they do there.
pub fn render(fx: &Fx, size: (u32, u32), at: Placement, background: Color) -> Image {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let bg = [
        background.r * background.a,
        background.g * background.a,
        background.b * background.a,
        background.a,
    ]
    .map(to_8_bits);
    let mut px = vec![bg; w * h];
    blend(fx, &mut px, size, at, to_8_bits);
    let mut pixels = Vec::with_capacity(w * h * 4);
    for p in px {
        let a = p[3].clamp(0.0, 1.0);
        // Light over nothing has no alpha to divide by: it's kept as it is, as the GPU's readback keeps it.
        let straight = |c: f32| {
            if a > 0.0 {
                (c / a).clamp(0.0, 1.0)
            } else {
                c.clamp(0.0, 1.0)
            }
        };
        let byte = |v: f32| (v * 255.0).round() as u8;
        pixels.extend([
            byte(straight(p[0])),
            byte(straight(p[1])),
            byte(straight(p[2])),
            byte(a),
        ]);
    }
    Image {
        width: size.0,
        height: size.1,
        pixels,
    }
}

/// `v` as an 8-bit channel holds it.
fn to_8_bits(v: f32) -> f32 {
    (v.clamp(0.0, 1.0) * 255.0).round() / 255.0
}

/// `fx` blended into premultiplied pixels, `size.0` to a row, source over.
pub fn draw(fx: &Fx, pixels: &mut [[f32; 4]], size: (u32, u32), at: Placement) {
    blend(fx, pixels, size, at, |v| v.min(1.0));
}

/// [`draw`], each blended channel kept as `store` keeps it.
fn blend(fx: &Fx, pixels: &mut [[f32; 4]], size: (u32, u32), at: Placement, store: impl Fn(f32) -> f32) {
    let w = size.0 as usize;
    each_pixel(fx, at, [0, 0, size.0, size.1], |x, y, c| {
        let d = &mut pixels[y as usize * w + x as usize];
        // A target holds no more than 1: light added past it is lost, as on the GPU.
        let keep = 1.0 - c[3];
        for k in 0..4 {
            d[k] = store(c[k] + d[k] * keep);
        }
    });
}

/// Calls `f` with each pixel each of `fx`'s shapes covers inside `region` (x0, y0, x1, y1 on the target), shape
/// after shape, in the order they're drawn: its x and y, and the shape's premultiplied color there, to blend
/// source over (light has alpha 0, so it adds). A renderer of its own draws an [`Fx`] with this.
pub fn each_pixel(fx: &Fx, at: Placement, region: [u32; 4], mut f: impl FnMut(u32, u32, [f32; 4])) {
    let [rx0, ry0, rx1, ry1] = region.map(i64::from);
    let s = at.scale;
    for i in fx.instances() {
        let quad = shade::quad(i, s);
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for c in quad {
            let (x, y) = (c[0] * s + at.offset[0], c[1] * s + at.offset[1]);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let xs = (x0.floor() as i64).max(rx0)..(x1.ceil() as i64).min(rx1);
        let ys = (y0.floor() as i64).max(ry0)..(y1.ceil() as i64).min(ry1);
        for y in ys {
            for x in xs.clone() {
                // The pixel's center, in the shapes' units, as the fragment shader finds it.
                let p = [(x as f32 + 0.5 - at.offset[0]) / s, (y as f32 + 0.5 - at.offset[1]) / s];
                let c = shade::shade(i, p, s);
                if c != [0.0; 4] {
                    f(x as u32, y as u32, c);
                }
            }
        }
    }
}
