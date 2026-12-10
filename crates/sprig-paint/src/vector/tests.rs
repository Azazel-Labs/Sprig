use super::*;

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn path_data_reads_every_command() {
    let (p, ok) = parse_path_data("M10 20 l5-5h3v4 C1,2 3,4 5,6 s1 1 2 2 Q0 0 1 1 t2 2 a5 5 0 0 1 10 0 z m1 1");
    assert!(ok);
    let s = p.segs();
    assert_eq!(s[0], Seg::Move([10.0, 20.0]));
    assert_eq!(s[1], Seg::Line([15.0, 15.0]));
    assert_eq!(s[2], Seg::Line([18.0, 15.0]));
    assert_eq!(s[3], Seg::Line([18.0, 19.0]));
    assert_eq!(s[4], Seg::Cubic([1.0, 2.0], [3.0, 4.0], [5.0, 6.0]));
    // `s` reflects the last control point about the current point.
    assert_eq!(s[5], Seg::Cubic([7.0, 8.0], [6.0, 7.0], [7.0, 8.0]));
    assert!(matches!(s.last(), Some(Seg::Move(_))));
    assert!(s.contains(&Seg::Close));
}

#[test]
fn packed_numbers_and_flags() {
    let (p, ok) = parse_path_data("M0,0L.5.5-1-1e1 A1 1 0 0110 0");
    assert!(ok);
    assert_eq!(p.segs()[1], Seg::Line([0.5, 0.5]));
    assert_eq!(p.segs()[2], Seg::Line([-1.0, -10.0]));
    assert!(matches!(p.segs().last(), Some(Seg::Cubic(_, _, [10.0, 0.0]))));
}

#[test]
fn path_data_draws_up_to_an_error() {
    let (p, ok) = parse_path_data("M0 0 L10 10 L 5 x 20 20");
    assert!(!ok);
    assert_eq!(p.segs(), &[Seg::Move([0.0, 0.0]), Seg::Line([10.0, 10.0])]);
}

#[test]
fn arcs_end_where_asked_and_bulge_the_right_way() {
    let mut b = PathBuilder::new();
    b.move_to([0.0, 0.0]);
    b.arc_to(5.0, 5.0, 0.0, false, true, [10.0, 0.0]);
    let p = b.finish();
    let mut lines = Polylines::default();
    flatten(&p, &IDENTITY, &IDENTITY, &mut lines);
    let pts = lines.get(0).0;
    assert_eq!(*pts.last().unwrap(), [10.0, 0.0]);
    // Sweep on, from left to right in y-down coordinates: the arc goes up (negative y).
    let top = pts.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    assert!(close(top, -5.0), "{top}");
}

#[test]
fn transforms_compose_left_to_right() {
    let t = parse_transform("translate(10 20) scale(2)").unwrap();
    assert_eq!(apply(&t, [1.0, 1.0]), [12.0, 22.0]);
    let r = parse_transform("rotate(90, 10, 10)").unwrap();
    let p = apply(&r, [20.0, 10.0]);
    assert!(close(p[0], 10.0) && close(p[1], 20.0), "{p:?}");
    assert!(close(max_scale(&t), 2.0));
    assert!(parse_transform("spin(3)").is_none());
}

#[test]
fn strokes_cover_their_width() {
    // A horizontal line stroked 4 wide with square caps is a 14 by 4 rectangle.
    let lines = runs(&[(&[[0.0, 0.0], [10.0, 0.0]], false)]);
    let mut out = Polylines::default();
    let s = Stroke {
        width: 4.0,
        cap: LineCap::Square,
        ..Stroke::default()
    };
    stroke(&lines, &s, 1.0, &mut out);
    assert_eq!(out.len(), 1);
    assert!(close(signed_area(out.get(0).0).abs() / 2.0, 56.0));
    // A right-angle miter adds a square at the corner.
    let lines = runs(&[(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]], false)]);
    out.clear();
    stroke(
        &lines,
        &Stroke {
            width: 2.0,
            ..Stroke::default()
        },
        1.0,
        &mut out,
    );
    assert_eq!(out.len(), 3);
    assert!(close(signed_area(out.get(2).0).abs() / 2.0, 1.0));
}

fn area(path: &Path, t: &Transform, style: &PathStyle) -> f32 {
    let (_, _, sub) = crate::cpu::snap_path(t);
    crate::cpu::path_mask(path, t, style, sub).cov.iter().sum()
}

#[test]
fn masks_cover_the_shape() {
    let fill = PathStyle::Fill(FillRule::NonZero);
    let mut b = PathBuilder::new();
    b.rect(0.0, 0.0, 10.0, 10.0, 0.0, 0.0);
    let rect = b.finish();
    assert!(close(area(&rect, &IDENTITY, &fill), 100.0));
    // Shifted by a fraction of a pixel, the coverage spreads but its total doesn't change.
    assert!(close(area(&rect, &[1.0, 0.0, 0.0, 1.0, 3.25, 7.5], &fill), 100.0));
    assert!(close(area(&rect, &[2.0, 0.0, 0.0, 3.0, 0.0, 0.0], &fill), 600.0));
    let mut b = PathBuilder::new();
    b.ellipse(20.0, 20.0, 10.0, 10.0);
    let circle = b.finish();
    // Flattened to within a tenth of a pixel, so a little under the true area.
    let a = area(&circle, &IDENTITY, &fill);
    assert!(a < PI * 100.0 && a > PI * 100.0 - 5.0, "{a}");
    // A stroke 2 wide around the circle covers the ring between radii 9 and 11.
    let ring = area(
        &circle,
        &IDENTITY,
        &PathStyle::Stroke(Stroke {
            width: 2.0,
            ..Stroke::default()
        }),
    );
    assert!((ring - PI * (121.0 - 81.0)).abs() < 3.0, "{ring}");
}

#[test]
fn fill_rules_differ_on_holes() {
    // Two squares wound the same way: nonzero fills the inner one, evenodd leaves a hole.
    let (p, _) = parse_path_data("M0 0h20v20h-20z M5 5h10v10h-10z");
    assert!(close(area(&p, &IDENTITY, &PathStyle::Fill(FillRule::NonZero)), 400.0));
    assert!(close(area(&p, &IDENTITY, &PathStyle::Fill(FillRule::EvenOdd)), 300.0));
}

#[test]
fn huge_paths_are_cut_off_at_the_mask_limit() {
    let mut b = PathBuilder::new();
    b.rect(0.0, 0.0, 5000.0, 10.0, 0.0, 0.0);
    let m = crate::cpu::path_mask(&b.finish(), &IDENTITY, &PathStyle::Fill(FillRule::NonZero), [0, 0]);
    assert_eq!(m.w, crate::cpu::MAX_PATH_MASK);
    // Every row inside is fully covered up to the cut.
    let row = &m.cov[5 * m.w..6 * m.w];
    assert!(row[1..].iter().all(|&c| close(c, 1.0)), "{:?}", &row[..4]);
}

fn spans(out: &Polylines) -> Vec<(f32, f32)> {
    out.iter().map(|(l, _)| (l[0][0], l[l.len() - 1][0])).collect()
}

fn runs(lines: &[(&[Point], bool)]) -> Polylines {
    let mut out = Polylines::default();
    for &(l, closed) in lines {
        out.push_run(l.iter().copied(), closed);
    }
    out
}

#[test]
fn dash_patterns_read_as_svg_does() {
    assert_eq!(Dash::new(&[2.0], 0.0).unwrap().lengths(), [2.0, 2.0]);
    assert_eq!(
        Dash::new(&[1.0, 2.0, 3.0], 0.0).unwrap().lengths(),
        [1.0, 2.0, 3.0, 1.0, 2.0, 3.0]
    );
    assert_eq!(Dash::new(&[0.0, 0.0], 0.0), None);
    assert_eq!(Dash::new(&[1.0, -1.0], 0.0), None);
    assert_eq!(Dash::new(&[], 0.0), None);
    assert_eq!(Dash::new(&[1.0; 11], 0.0).unwrap().lengths().len(), MAX_DASHES);
}

#[test]
fn dashes_cut_lines_from_their_offset() {
    let line = runs(&[(&[[0.0, 0.0], [4.0, 0.0], [10.0, 0.0]], false)]);
    let mut out = Polylines::default();
    dash(&line, &Dash::new(&[2.0, 1.0], 0.0).unwrap(), &mut out);
    assert_eq!(spans(&out), [(0.0, 2.0), (3.0, 5.0), (6.0, 8.0), (9.0, 10.0)]);
    // The dash across the corner keeps it.
    assert_eq!(out.get(1).0, [[3.0, 0.0], [4.0, 0.0], [5.0, 0.0]]);
    out.clear();
    dash(&line, &Dash::new(&[2.0, 1.0], 1.0).unwrap(), &mut out);
    assert_eq!(spans(&out), [(0.0, 1.0), (2.0, 4.0), (5.0, 7.0), (8.0, 10.0)]);
    // A negative offset counts back into the pattern.
    out.clear();
    dash(&line, &Dash::new(&[2.0, 1.0], -1.0).unwrap(), &mut out);
    assert_eq!(spans(&out)[0], (1.0, 3.0));
    // A dash of zero length is a dot.
    out.clear();
    dash(&line, &Dash::new(&[0.0, 5.0], 0.0).unwrap(), &mut out);
    assert_eq!(out.len(), 3);
    assert!(out.iter().all(|(l, _)| l.iter().all(|p| *p == l[0])));
}

#[test]
fn closed_dashes_meet_at_the_start() {
    let ring: &[Point] = &[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
    let square = runs(&[(ring, true)]);
    let mut out = Polylines::default();
    dash(&square, &Dash::new(&[3.0, 1.0], 2.0).unwrap(), &mut out);
    assert_eq!(out.len(), 4, "{out:?}");
    // The last dash, up the left side, runs on through the start to (1, 0).
    assert_eq!(out.get(0).0.first(), Some(&[0.0, 2.0]));
    assert_eq!(out.get(0).0.last(), Some(&[1.0, 0.0]));
    // The others are as cut.
    assert_eq!(spans(&out)[1..], [(2.0, 4.0), (4.0, 3.0), (2.0, 0.0)]);
    // Always on: still a closed ring.
    out.clear();
    dash(&square, &Dash::new(&[100.0, 1.0], 0.0).unwrap(), &mut out);
    assert_eq!(out.iter().collect::<Vec<_>>(), [(ring, true)]);
}

/// Paths hash apart however little they differ: a point nudged by one bit, a segment of another kind, or
/// the same points in another order.
#[test]
fn path_keys_tell_paths_apart() {
    let mut keys = std::collections::HashSet::new();
    let mut n = 0;
    for i in 0..64u32 {
        for j in 0..64u32 {
            let (x, y) = (f32::from_bits(0x4120_0000 + i), f32::from_bits(0x4120_0000 + j));
            let mut a = PathBuilder::new();
            a.move_to([x, y]);
            a.line_to([y, x]);
            let mut b = PathBuilder::new();
            b.move_to([x, y]);
            b.quad_to([y, x], [y, x]);
            let mut c = PathBuilder::new();
            c.move_to([y, x]);
            c.line_to([x, y]);
            c.close();
            for p in [a, b, c] {
                keys.insert(p.finish().key());
                n += 1;
            }
        }
    }
    assert_eq!(keys.len(), n);
}
