use super::*;

/// Paths snap as floor and round would have them, at every quarter, at the edges of each, and far out.
#[test]
fn paths_snap_as_floor_and_round_would() {
    let reference = |v: f32| {
        let o = v.floor();
        let sub = ((v - o) * 4.0).round() as u8;
        if sub == 4 { (o + 1.0, 0) } else { (o, sub) }
    };
    let mut values = vec![
        0.0,
        -0.0,
        0.125 - 2f32.powi(-27),
        1e7,
        -1e7,
        8_388_607.5,
        -8_388_607.5,
        1e9,
        -1e9,
    ];
    for whole in [-70_000i32, -3, -1, 0, 1, 2, 999, 70_000] {
        for eighth in 0..8 {
            let v = whole as f32 + eighth as f32 / 8.0;
            values.extend([v, v.next_up(), v.next_down()]);
        }
    }
    let mut x = 0x9e37_79b9u32;
    for _ in 0..100_000 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        values.push(f32::from_bits(x));
    }
    for v in values.into_iter().filter(|v| v.is_finite()) {
        let (ox, oy, sub) = snap_path(&[1.0, 0.0, 0.0, 1.0, v, -v]);
        let (rx, sx) = reference(v);
        let (ry, sy) = reference(-v);
        assert_eq!((ox, oy, sub), (rx, ry, [sx, sy]), "{v}");
    }
}

#[test]
fn glyphs_snap_to_the_nearest_quarter_pixel() {
    // As whole pixels and the quarter past them, rounded up past an eighth short of the next pixel.
    let old = |x: f32| {
        let ox = x.floor();
        let sub = ((x - ox) * 4.0 + 0.5).floor() as u8;
        if sub == 4 { (ox + 1.0, 0) } else { (ox, sub) }
    };
    for i in -40_000..40_000 {
        for x in [i as f32 * 0.0625, i as f32 * 0.37 + 0.001, i as f32 * 25.123] {
            let (sx, sy, sub) = snap_glyph(x, x);
            assert_eq!((sx, sub), old(x), "{x}");
            assert_eq!(sy, (x + 0.5).floor(), "{x}");
        }
    }
    assert_eq!(snap_glyph(2.874, 0.0), (2.0, 0.0, 3));
    assert_eq!(snap_glyph(2.876, 0.0), (3.0, 0.0, 0));
    assert_eq!(snap_glyph(-0.1, -0.5), (0.0, 0.0, 0));
    assert_eq!(snap_glyph(-0.3, 0.0), (-1.0, 0.0, 3));
}

#[test]
fn floor_i32_is_floor_px_converted() {
    let mut xs = vec![
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        0.0,
        -0.0,
        2_147_483_648.0,
        -2_147_483_648.0,
        -2_147_483_904.0,
        2_147_483_520.0,
        -2_147_483_520.0,
        1e10,
        -1e10,
        0.99999994,
        -0.99999994,
    ];
    // Every quarter of an eighth of a pixel across a page, and the floats either side of each.
    for k in -(1 << 21)..(1 << 21) {
        let x = k as f32 / 32.0;
        xs.extend([x, x.next_up(), x.next_down()]);
    }
    for x in xs {
        assert_eq!(floor_i32(x), floor_px(x) as i32, "{x}");
    }
}

#[test]
fn round_px_rounds_as_f32_round() {
    let mut xs = vec![
        0.0,
        -0.0,
        0.5,
        -0.5,
        1.5,
        -1.5,
        2.5,
        0.49999997,
        -0.49999997,
        8_388_607.5,
        -8_388_607.5,
        8_388_608.0,
        1e10,
        -1e10,
        f32::MAX,
        f32::MIN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MIN_POSITIVE,
    ];
    xs.extend((-40_000..40_000).map(|i| i as f32 * 0.0137));
    xs.extend((0..2000).map(|i| f32::from_bits(0x4AFF_FF00 + i)));
    for x in xs {
        assert_eq!(round_px(x).to_bits(), x.round().to_bits(), "{x}");
    }
    assert!(round_px(f32::NAN).is_nan());
}

/// A straight edge's coverage is the area of the pixel's square inside it, at any angle and distance, to
/// within what 256 × 256 samples of the square can tell; along an axis it's `0.5 - d`, as before.
#[test]
fn edge_coverage_is_the_area_inside_a_straight_edge() {
    let n = 256;
    for k in 0..24 {
        let angle = k as f32 * std::f32::consts::TAU / 24.0 + 0.1;
        let normal = [angle.cos(), angle.sin()];
        for step in -10..=10 {
            let d = step as f32 * 0.09;
            let mut inside = 0;
            for i in 0..n {
                for j in 0..n {
                    let (x, y) = ((i as f32 + 0.5) / n as f32 - 0.5, (j as f32 + 0.5) / n as f32 - 0.5);
                    // A point is inside when it's on the inner side of the edge: its distance along the
                    // normal is less than the center's distance to the edge says.
                    if x * normal[0] + y * normal[1] + d < 0.0 {
                        inside += 1;
                    }
                }
            }
            let area = inside as f32 / (n * n) as f32;
            let cov = edge_coverage(d, normal);
            assert!((cov - area).abs() < 0.01, "angle {angle}, d {d}: {cov} against {area}");
        }
    }
    for d in [-0.7, -0.5, -0.2, 0.0, 0.3, 0.5, 0.9] {
        for n in [[1.0, 0.0], [0.0, -1.0]] {
            assert_eq!(edge_coverage(d, n), (0.5 - d).clamp(0.0, 1.0), "{d} {n:?}");
        }
    }
}
