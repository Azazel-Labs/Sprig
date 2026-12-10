use super::*;

fn sized(width: f32, height: f32) -> Style {
    Style {
        size: Size {
            width: sprig_flow::Dimension::length(width),
            height: sprig_flow::Dimension::length(height),
        },
        ..Style::default()
    }
}

/// Boxes with the same style share it; a style no box has any more is let go of, and its place filled again.
#[test]
fn styles_are_kept_once_and_let_go_of() {
    let mut b = Boxes::default();
    let (a, wide, tall) = (Style::default(), sized(10.0, 1.0), sized(1.0, 20.0));
    let n: Vec<NodeId> = (0..6)
        .map(|i| b.leaf(if i % 2 == 0 { a.clone() } else { wide.clone() }, Kind::Document))
        .collect();
    assert_eq!(b.distinct_styles(), 2);
    assert_eq!((b.style(n[0]), b.style(n[1])), (&a, &wide));
    b.set_style(n[0], tall.clone());
    assert_eq!(b.distinct_styles(), 3);
    assert_eq!((b.style(n[0]), b.style(n[2])), (&tall, &a));
    b.set_style(n[0], a.clone());
    assert_eq!(b.distinct_styles(), 2);
    let places = b.styles.len();
    b.set_style(n[1], tall.clone());
    assert_eq!(b.styles.len(), places);
    assert_eq!((b.style(n[1]), b.style(n[3]), b.style(n[0])), (&tall, &wide, &a));
    // Setting a box's own style again keeps it where it is.
    let at = b.style_of[index(n[3])];
    b.set_style(n[3], wide.clone());
    assert_eq!(b.style_of[index(n[3])], at);
    b.clear();
    assert_eq!(b.distinct_styles(), 0);
}
