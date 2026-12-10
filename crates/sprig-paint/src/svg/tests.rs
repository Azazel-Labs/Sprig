use super::*;

#[test]
fn view_boxes_fit_as_asked() {
    let content = Rect::new(10.0, 20.0, 200.0, 100.0);
    // Meet: scaled by the smaller ratio, centered.
    let t = viewport_transform(content, Some([0.0, 0.0, 10.0, 10.0]), Some(([0.5, 0.5], false)));
    assert_eq!(t, [10.0, 0.0, 0.0, 10.0, 60.0, 20.0]);
    // Slice: the larger, aligned to the start.
    let t = viewport_transform(content, Some([0.0, 0.0, 10.0, 10.0]), Some(([0.0, 0.0], true)));
    assert_eq!(t, [20.0, 0.0, 0.0, 20.0, 10.0, 20.0]);
    let t = viewport_transform(content, Some([5.0, 5.0, 10.0, 10.0]), None);
    assert_eq!(t, [20.0, 0.0, 0.0, 10.0, -90.0, -30.0]);
    assert_eq!(fit("xMaxYMin slice"), Some(Some(([1.0, 0.0], true))));
    assert_eq!(fit("xMidYMax"), Some(Some(([0.5, 1.0], false))));
    assert_eq!(fit("none"), Some(None));
    assert_eq!(fit("xMidYMad"), None);
}

#[test]
fn text_positions_take_the_first_of_a_list() {
    let p = parse(
        "text",
        &[("x", "10 20 30"), ("dx", "3,4"), ("y", "50%")],
        0,
        [100.0, 80.0],
    );
    assert_eq!(p.role, Role::Text);
    assert_eq!(p.placed, [Some(10.0), Some(40.0)]);
    assert_eq!(p.shift, [3.0, 0.0]);
    let t = parse("tspan", &[], 0, [100.0, 80.0]);
    assert_eq!((t.role, t.placed), (Role::Other, [None, None]));
}

#[test]
fn attributes_parse_into_shapes() {
    let p = parse(
        "rect",
        &[
            ("width", "50%"),
            ("height", "10"),
            ("rx", "2"),
            ("fill", "currentColor"),
            ("stroke", "none"),
        ],
        0,
        [40.0, 40.0],
    );
    assert_eq!(p.role, Role::Shape);
    assert!(!p.path.unwrap().is_empty());
    let g = parse(
        "g",
        &[("opacity", "50%"), ("transform", "translate(3)"), ("fill", "bogus")],
        0,
        [1.0, 1.0],
    );
    assert_eq!(g.transform.unwrap()[4], 3.0);
}
