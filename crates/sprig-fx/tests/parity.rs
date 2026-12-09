//! The GPU draws what the CPU reference draws: every kind of shape, with each option, within a step or two of 8-bit
//! rounding.

use sprig_fx::cpu::{self, Placement};
use sprig_fx::gpu::FxRenderer;
use sprig_fx::lightning::{Bolt, Crackle, bolt, crackle};
use sprig_fx::{Cap, Fill, Fx, Stroke};
use sprig_layout::RRect;
use sprig_layout::Rect;
use sprig_style::values::Color;
use sprig_wgpu::{headless_device, wgpu};

const SIZE: (u32, u32) = (200, 140);

fn scene() -> Fx {
    let mut fx = Fx::new();
    let red = Color::rgba(0.9, 0.2, 0.1, 1.0);
    let blue = Color::rgba(0.1, 0.4, 1.0, 0.8);
    let gold = Color::rgba(1.0, 0.8, 0.2, 1.0);
    fx.line([10.0, 10.0], [70.0, 30.0], &Stroke::new(5.0, red));
    fx.line([10.0, 40.0], [70.0, 44.0], &Stroke::new(0.3, gold));
    fx.line(
        [10.0, 52.0],
        [70.0, 52.0],
        &Stroke::new(3.0, blue).cap(Cap::Butt).dash(6.0, 3.0).phase(1.5),
    );
    fx.polyline(
        &[[80.0, 10.0], [110.0, 40.0], [130.0, 12.0], [150.0, 38.0]],
        false,
        &Stroke::new(6.0, blue).gradient(gold),
    );
    fx.polyline_widths(
        &[[160.0, 10.0], [190.0, 30.0], [170.0, 55.0]],
        &[1.0, 6.0, 2.0],
        true,
        &Stroke::new(3.0, red).cap(Cap::Square),
    );
    fx.disc([25.0, 80.0], 12.0, &Fill::new(red).gradient(gold).feather(1.5));
    fx.ring([60.0, 80.0], 11.0, &Stroke::new(3.0, blue).glow(6.0, 0.8));
    fx.arc([100.0, 80.0], 13.0, 0.5, 3.5, &Stroke::new(4.0, gold).cap(Cap::Round));
    fx.pie([140.0, 80.0], 14.0, -1.0, 2.0, &Fill::new(blue));
    fx.rect([165.0, 66.0], [28.0, 26.0], 6.0, &Fill::new(gold).glow(5.0, 0.6));
    fx.rect_stroke([12.0, 104.0], [60.0, 28.0], 8.0, &Stroke::new(2.5, red).dash(5.0, 4.0));
    bolt(&mut fx, [90.0, 110.0], [190.0, 125.0], 3, &Bolt::default());
    let button = RRect::new(
        Rect {
            x: 95.0,
            y: 100.0,
            w: 60.0,
            h: 24.0,
        },
        [6.0; 4],
    );
    crackle(&mut fx, &button, 0.42, 11, &Crackle::default());
    fx
}

#[test]
fn the_gpu_draws_what_the_cpu_draws() {
    let Some((device, queue)) = headless_device() else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let fx = scene();
    let background = Color::rgba(0.08, 0.09, 0.12, 1.0);
    for at in [
        Placement::default(),
        Placement {
            offset: [7.25, -3.5],
            scale: 0.75,
        },
    ] {
        let want = cpu::render(&fx, SIZE, at, background);
        let mut renderer = FxRenderer::new(&device, wgpu::TextureFormat::Rgba8Unorm);
        let clear = wgpu::Color {
            r: f64::from(background.r),
            g: f64::from(background.g),
            b: f64::from(background.b),
            a: 1.0,
        };
        let got = renderer.capture(&device, &queue, &fx, SIZE, at, clear);
        assert_eq!((got.width, got.height), (want.width, want.height));
        let mut worst = 0;
        let mut off = 0;
        for (i, (g, w)) in got.pixels.iter().zip(&want.pixels).enumerate() {
            let d = g.abs_diff(*w);
            worst = worst.max(d);
            // Blending many additive layers on the GPU rounds each to 8 bits; allow a few steps.
            if d > 3 {
                off += 1;
                if off < 5 {
                    let p = i / 4;
                    eprintln!(
                        "({}, {}) channel {}: gpu {g} cpu {w}",
                        p as u32 % SIZE.0,
                        p as u32 / SIZE.0,
                        i % 4
                    );
                }
            }
        }
        assert!(
            off == 0,
            "{off} channels differ by more than 3 (worst {worst}) at {at:?}"
        );
    }
}
