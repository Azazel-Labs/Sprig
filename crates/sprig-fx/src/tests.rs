use sprig_layout::RRect;
use sprig_layout::Rect;
use sprig_style::values::Color;

use super::cpu::{Placement, draw, render};
use super::lightning::{Crackle, crackle, outline_point};
use super::*;

const RED: Color = Color::rgba(1.0, 0.0, 0.0, 1.0);
/// Half alpha, as the 8 bits a color is kept in have it.
const HALF: f32 = 128.0 / 255.0;

/// `fx` drawn over nothing: premultiplied pixels.
fn raster(fx: &Fx, size: (u32, u32)) -> Vec<[f32; 4]> {
    let mut px = vec![[0.0; 4]; (size.0 * size.1) as usize];
    draw(fx, &mut px, size, Placement::default());
    px
}

fn at(px: &[[f32; 4]], w: u32, x: u32, y: u32) -> [f32; 4] {
    px[(y * w + x) as usize]
}

#[test]
fn a_line_covers_its_width_with_soft_edges() {
    let mut fx = Fx::new();
    // 4 wide, centered on y = 10: rows 8 and 11 are its edges, inside; rows 7 and 12 outside.
    fx.line([5.0, 10.0], [35.0, 10.0], &Stroke::new(4.0, RED));
    let px = raster(&fx, (40, 20));
    assert_eq!(at(&px, 40, 20, 9), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(at(&px, 40, 20, 8)[3], 1.0);
    assert_eq!(at(&px, 40, 20, 7)[3], 0.0);
    assert_eq!(at(&px, 40, 20, 12)[3], 0.0);
    // Round caps reach 2 past each end; a pixel half on the edge is half covered.
    assert_eq!(at(&px, 40, 4, 9)[3], 1.0);
    assert_eq!(at(&px, 40, 1, 9)[3], 0.0);
    let mut fx = Fx::new();
    fx.line([0.0, 10.0], [40.0, 10.0], &Stroke::new(3.0, RED));
    let edge = at(&raster(&fx, (40, 20)), 40, 20, 8)[3];
    assert!((edge - 0.5).abs() < 1e-5, "{edge}");
}

#[test]
fn caps() {
    let reach = |cap: Cap| {
        let mut fx = Fx::new();
        fx.line([10.0, 10.0], [20.0, 10.0], &Stroke::new(6.0, RED).cap(cap));
        let px = raster(&fx, (40, 20));
        (0..40).filter(|&x| at(&px, 40, x, 10)[3] > 0.5).count()
    };
    assert_eq!(reach(Cap::Butt), 10);
    assert_eq!(reach(Cap::Square), 16);
    assert_eq!(reach(Cap::Round), 16);
}

#[test]
fn joints_cover_each_pixel_once() {
    // A translucent zigzag with sharp turns: no pixel is darker than one coat, and the joints have no gaps.
    let mut fx = Fx::new();
    let half = Color::rgba(1.0, 0.0, 0.0, 0.5);
    let points = [[5.0, 35.0], [20.0, 5.0], [35.0, 35.0], [50.0, 8.0], [58.0, 30.0]];
    fx.polyline(&points, false, &Stroke::new(8.0, half));
    let px = raster(&fx, (64, 40));
    let most = px.iter().map(|p| p[3]).fold(0.0, f32::max);
    assert!(most <= HALF + 1e-5, "a pixel was covered twice: {most}");
    for p in &points[1..4] {
        let a = at(&px, 64, p[0] as u32, p[1] as u32)[3];
        assert!((a - HALF).abs() < 1e-5, "the joint at {p:?} has {a}");
    }
    // Closed, the last segment meets the first in a joint as well.
    let mut fx = Fx::new();
    fx.polyline(
        &[[10.0, 10.0], [50.0, 10.0], [30.0, 35.0]],
        true,
        &Stroke::new(6.0, half),
    );
    let px = raster(&fx, (64, 40));
    assert!(px.iter().map(|p| p[3]).fold(0.0, f32::max) <= HALF + 1e-5);
    assert!((at(&px, 64, 10, 10)[3] - HALF).abs() < 1e-5);
}

#[test]
fn dashes_skip_their_gaps() {
    let mut fx = Fx::new();
    fx.line(
        [0.0, 5.0],
        [40.0, 5.0],
        &Stroke::new(2.0, RED).cap(Cap::Butt).dash(5.0, 5.0),
    );
    let px = raster(&fx, (40, 10));
    let row: Vec<bool> = (0..40).map(|x| at(&px, 40, x, 5)[3] > 0.5).collect();
    assert!(row[1] && row[3] && !row[6] && !row[8] && row[11] && !row[16]);
    // The phase moves them along.
    let mut fx = Fx::new();
    fx.line(
        [0.0, 5.0],
        [40.0, 5.0],
        &Stroke::new(2.0, RED).cap(Cap::Butt).dash(5.0, 5.0).phase(5.0),
    );
    let px = raster(&fx, (40, 10));
    assert!(at(&px, 40, 1, 5)[3] < 0.5 && at(&px, 40, 6, 5)[3] > 0.5);
}

#[test]
fn thin_lines_fade_instead_of_breaking_up() {
    let mut fx = Fx::new();
    fx.line([0.0, 5.5], [40.0, 5.5], &Stroke::new(0.25, RED));
    let px = raster(&fx, (40, 10));
    let a = at(&px, 40, 20, 5)[3];
    assert!((a - 0.25).abs() < 1e-5, "{a}");
    // The same however it lies against the pixels: a slanted one too.
    let mut fx = Fx::new();
    fx.line([0.0, 0.0], [40.0, 13.0], &Stroke::new(0.5, RED));
    let px = raster(&fx, (40, 20));
    let col: f32 = (0..20).map(|y| at(&px, 40, 20, y)[3]).sum();
    assert!(
        (col - 0.5 * (1.0f32 + (13.0f32 / 40.0).powi(2)).sqrt()).abs() < 0.08,
        "{col}"
    );
}

#[test]
fn gradients_run_along_a_polyline() {
    let mut fx = Fx::new();
    let blue = Color::rgba(0.0, 0.0, 1.0, 1.0);
    fx.polyline(
        &[[0.0, 5.0], [20.0, 5.0], [40.0, 5.0]],
        false,
        &Stroke::new(4.0, RED).gradient(blue).cap(Cap::Butt),
    );
    let px = raster(&fx, (40, 10));
    let start = at(&px, 40, 0, 5);
    let mid = at(&px, 40, 20, 5);
    let end = at(&px, 40, 39, 5);
    assert!(start[0] > 0.95 && end[2] > 0.95, "{start:?} {end:?}");
    assert!((mid[0] - 0.5).abs() < 0.05 && (mid[2] - 0.5).abs() < 0.05, "{mid:?}");
}

#[test]
fn discs_rings_arcs_pies_and_rects() {
    let mut fx = Fx::new();
    fx.disc([10.0, 10.0], 5.0, &Fill::new(RED));
    fx.ring([30.0, 10.0], 6.0, &Stroke::new(2.0, RED));
    // A quarter arc and a quarter pie from the x axis clockwise: the lower right quarter.
    fx.arc(
        [10.0, 30.0],
        6.0,
        0.0,
        std::f32::consts::FRAC_PI_2,
        &Stroke::new(2.0, RED).cap(Cap::Butt),
    );
    fx.pie([30.0, 30.0], 7.0, 0.0, std::f32::consts::FRAC_PI_2, &Fill::new(RED));
    fx.rect([42.0, 4.0], [14.0, 12.0], 3.0, &Fill::new(RED));
    fx.rect_stroke([42.0, 24.0], [14.0, 12.0], 3.0, &Stroke::new(2.0, RED));
    let px = raster(&fx, (60, 40));
    let a = |x, y| at(&px, 60, x, y)[3];
    assert_eq!(a(10, 10), 1.0);
    assert_eq!(a(16, 10), 0.0);
    assert_eq!(a(30, 10), 0.0, "a ring is hollow");
    assert_eq!(a(35, 9), 1.0);
    assert_eq!(a(13, 34), 1.0, "the arc's middle, below right of its center");
    assert_eq!(a(6, 25), 0.0, "and not above left");
    assert_eq!(a(33, 33), 1.0);
    assert_eq!(a(27, 27), 0.0);
    assert_eq!(a(49, 10), 1.0);
    assert_eq!(a(42, 4), 0.0, "a rounded corner");
    assert_eq!(a(49, 30), 0.0, "an outline is hollow");
    assert_eq!(a(42, 30), 1.0);
}

#[test]
fn light_adds_and_glows() {
    let mut fx = Fx::new();
    let dim = Color::rgba(0.2, 0.4, 0.8, 1.0);
    fx.line([5.0, 10.0], [35.0, 10.0], &Stroke::new(2.0, dim).glow(6.0, 0.5).add());
    let gray = Color::rgba(0.25, 0.25, 0.25, 1.0);
    let image = render(&fx, (40, 20), Placement::default(), gray);
    let p = image.pixel(20, 9);
    assert_eq!(p[3], 255, "light leaves alpha as it was");
    assert!(p[2] > 240 && p[0] > 100, "{p:?}");
    let near = image.pixel(20, 13);
    let far = image.pixel(20, 18);
    assert!(near[2] > 64 + 10, "the glow reaches past the edge: {near:?}");
    assert_eq!(far, [64, 64, 64, 255], "and ends at its radius");
}

#[test]
fn placement_scales_and_moves() {
    let mut fx = Fx::new();
    fx.disc([5.0, 5.0], 2.0, &Fill::new(RED));
    let mut px = vec![[0.0; 4]; 40 * 40];
    draw(
        &fx,
        &mut px,
        (40, 40),
        Placement {
            offset: [10.0, 20.0],
            scale: 2.0,
        },
    );
    assert_eq!(at(&px, 40, 20, 30)[3], 1.0);
    assert_eq!(at(&px, 40, 25, 30)[3], 0.0);
    assert_eq!(at(&px, 40, 22, 30)[3], 1.0, "a radius of 2 is 4 pixels at 2x");
    assert_eq!(at(&px, 40, 24, 30)[3], 0.0);
}

#[test]
fn the_outline_goes_around_clockwise() {
    let shape = RRect::new(
        Rect {
            x: 10.0,
            y: 20.0,
            w: 100.0,
            h: 40.0,
        },
        [8.0; 4],
    );
    let (top, n) = outline_point(&shape, 0.1);
    assert!((top[1] - 20.0).abs() < 1e-4 && n == [0.0, -1.0], "{top:?} {n:?}");
    // It's continuous: no jump between neighbors, all the way round.
    let mut last = outline_point(&shape, 0.0).0;
    for i in 1..=400 {
        let (p, n) = outline_point(&shape, i as f32 / 400.0);
        assert!(dist(p, last) < 1.5, "a jump at {i}: {last:?} to {p:?}");
        assert!((n[0].hypot(n[1]) - 1.0).abs() < 1e-4);
        // Out is away from the middle.
        assert!((p[0] - 60.0) * n[0] + (p[1] - 40.0) * n[1] > 0.0);
        last = p;
    }
}

#[test]
fn lightning_is_a_function_of_time() {
    let shape = RRect::new(
        Rect {
            x: 40.0,
            y: 30.0,
            w: 120.0,
            h: 40.0,
        },
        [10.0; 4],
    );
    let style = Crackle::default();
    let frame = |t: f64| {
        let mut fx = Fx::new();
        crackle(&mut fx, &shape, t, 7, &style);
        fx.instances().to_vec()
    };
    assert!(!frame(0.3).is_empty());
    assert_eq!(frame(0.3), frame(0.3));
    assert_ne!(frame(0.3), frame(1.3));
    // Another element's lightning differs.
    let mut other = Fx::new();
    crackle(&mut other, &shape, 0.3, 8, &style);
    assert_ne!(other.instances(), frame(0.3).as_slice());
}

#[test]
fn shapes_are_drawn_where_their_quads_are() {
    // Every pixel a shape colors is inside the quad the GPU draws it over (with its glow and feather).
    let mut fx = Fx::new();
    fx.polyline_widths(
        &[[10.0, 40.0], [30.0, 12.0], [50.0, 44.0]],
        &[1.0, 9.0, 3.0],
        false,
        &Stroke::new(4.0, RED).glow(7.0, 1.0).feather(2.0),
    );
    fx.arc([80.0, 30.0], 12.0, 1.0, 4.0, &Stroke::new(5.0, RED).glow(5.0, 1.0));
    fx.rect_stroke([20.0, 60.0], [60.0, 20.0], 6.0, &Stroke::new(0.3, RED).glow(4.0, 1.0));
    for i in fx.instances() {
        let mut one = Fx::new();
        one.instances.push(*i);
        let px = raster(&one, (120, 100));
        let q = shade::quad(i, 1.0);
        let (x0, x1) = (
            q.iter().map(|c| c[0]).fold(f32::MAX, f32::min),
            q.iter().map(|c| c[0]).fold(f32::MIN, f32::max),
        );
        let (y0, y1) = (
            q.iter().map(|c| c[1]).fold(f32::MAX, f32::min),
            q.iter().map(|c| c[1]).fold(f32::MIN, f32::max),
        );
        for y in 0..100 {
            for x in 0..120 {
                let edge =
                    (x as f32) < x0 + 1.0 || (x as f32) > x1 - 2.0 || (y as f32) < y0 + 1.0 || (y as f32) > y1 - 2.0;
                if edge {
                    assert_eq!(at(&px, 120, x, y), [0.0; 4], "drawn at the quad's edge, {x},{y}: {i:?}");
                }
            }
        }
    }
}

#[test]
fn lightning_reuses_its_buffers() {
    // A frame like the one before allocates nothing: the instances and the generators' buffers are kept.
    let shape = RRect::new(
        Rect {
            x: 40.0,
            y: 30.0,
            w: 120.0,
            h: 40.0,
        },
        [10.0; 4],
    );
    let style = Crackle::default();
    let mut fx = Fx::new();
    let mut most = 0;
    for f in 0..200 {
        fx.clear();
        crackle(&mut fx, &shape, f64::from(f) / 30.0, 3, &style);
        most = most.max(fx.len());
    }
    let kept = (fx.instances.capacity(), fx.scratch.capacities());
    for f in 0..200 {
        fx.clear();
        crackle(&mut fx, &shape, f64::from(f) / 30.0, 3, &style);
    }
    assert_eq!((fx.instances.capacity(), fx.scratch.capacities()), kept);
    assert!(kept.0 >= most);
}
