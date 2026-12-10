//! Tests of where presses and drags land: a widget reads them in its own box wherever it's drawn (in a dragged
//! window, a fixed popup, a scaled or scrolled container), found here by hit testing alone.

use sprig_components::{self as c, Made};
use sprig_document::{Button, Input, Pointer, Rect, User};

use super::tests_tools::{click, down, has_class, mounted, run, up};
use super::*;

/// Where `node` is hit, found by hit testing alone: the box around the page points whose element is it or in
/// it.
fn hit_area(doc: &Document, node: NodeId) -> Rect {
    let hits = |x: f32, y: f32| {
        doc.hit_test(x, y)
            .is_some_and(|h| h == node || doc.tree().ancestors(h).any(|a| a == node))
    };
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for y in (0..600).step_by(4) {
        for x in (0..900).step_by(4) {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            if hits(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    assert!(x0 <= x1, "{node:?} isn't hit anywhere");
    // To the pixel, across its middle.
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    while hits(x0 - 1.0, cy) {
        x0 -= 1.0;
    }
    while hits(x1 + 1.0, cy) {
        x1 += 1.0;
    }
    while hits(cx, y0 - 1.0) {
        y0 -= 1.0;
    }
    while hits(cx, y1 + 1.0) {
        y1 += 1.0;
    }
    Rect::new(x0 - 0.5, y0 - 0.5, x1 - x0 + 1.0, y1 - y0 + 1.0)
}

fn middle(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn hover(doc: &mut Document, (x, y): (f32, f32)) {
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(x, y)));
}

fn with_class(doc: &Document, root: NodeId, class: &str) -> NodeId {
    let all: Vec<NodeId> = doc
        .tree()
        .descendants(root)
        .filter(|&n| has_class(doc, n, class))
        .collect();
    assert_eq!(all.len(), 1, "{class}");
    all[0]
}

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

/// Presses `at`, drags to `to` and lets go there, running the UI after each.
fn drag(ui: &mut Ui, doc: &mut Document, at: (f32, f32), to: (f32, f32)) {
    down(doc, at, Button::Primary);
    run(ui, doc);
    hover(doc, to);
    run(ui, doc);
    up(doc, to, Button::Primary);
    run(ui, doc);
}

/// A color picker in a window dragged from where it started opens at its chip and picks where it's pressed,
/// with its thumb under the pointer. The window's translate doesn't hold the picker's fixed popup, so the popup
/// isn't drawn moved by it, and what places it and reads presses on it doesn't take it as moved.
#[test]
fn a_color_picker_in_a_moved_window_picks_where_it_is_pressed() {
    let (mut doc, mut ui) = mounted();
    let c = ui.var([0.5f32, 0.5, 0.5, 1.0]);
    let root = ui.root();
    let body = ui.window(&mut doc, root, "Colors");
    let node = ui.color(&mut doc, body, "Color", &c);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    // The window dragged by its title.
    let window = doc.tree().get(body).unwrap().parent().unwrap();
    let title = doc.tree().children(window).next().unwrap();
    let t = hit_area(&doc, title);
    let from = (t.x + 10.0, t.y + t.h / 2.0);
    drag(&mut ui, &mut doc, from, (from.0 + 150.0, from.1 + 90.0));
    assert_eq!(doc.translate(window), Some((170.0, 110.0)));

    let made = Made::find(&doc, node, &c::COLOR);
    let (swatch, popup) = (made.handle.unwrap(), made.body.unwrap());
    let chip = hit_area(&doc, swatch);
    click(&mut doc, middle(chip));
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, popup, "open"));
    let square = with_class(&doc, popup, "sp-sv");
    let r = hit_area(&doc, square);
    // At the chip, below or above it.
    assert!((r.x - chip.x).abs() < 16.0, "{r:?} by {chip:?}");
    assert!(r.y > chip.bottom() || r.bottom() < chip.y, "{r:?} by {chip:?}");
    // Drawn where it's hit.
    let d = doc.drawn_rect(square).unwrap();
    assert!(
        [d.x - r.x, d.y - r.y, d.w - r.w, d.h - r.h]
            .iter()
            .all(|e| e.abs() < 0.01),
        "drawn {d:?}, hit {r:?}"
    );

    // Its middle: half saturation, half value.
    click(&mut doc, middle(r));
    run(&mut ui, &mut doc);
    assert!(close(c.peek(), [0.5, 0.25, 0.25, 1.0]), "{:?}", c.peek());
    // Dragged a quarter of the way in from its top-left corner: a quarter saturation, three quarters value, with
    // the thumb under the pointer.
    let to = (r.x + r.w / 4.0, r.y + r.h / 4.0);
    down(&mut doc, middle(r), Button::Primary);
    run(&mut ui, &mut doc);
    hover(&mut doc, to);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    let (tx, ty) = middle(doc.drawn_rect(with_class(&doc, popup, "sp-sv-thumb")).unwrap());
    assert!(
        (tx - to.0).abs() < 1.0 && (ty - to.1).abs() < 1.0,
        "thumb at {tx},{ty}, pointer at {to:?}"
    );
    up(&mut doc, to, Button::Primary);
    run(&mut ui, &mut doc);
    assert!(close(c.peek(), [0.75, 0.5625, 0.5625, 1.0]), "{:?}", c.peek());
    // The hue strip's middle: cyan's hue.
    let strip = doc
        .tree()
        .descendants(popup)
        .find(|&n| has_class(&doc, n, "sp-strip"))
        .unwrap();
    let at = middle(hit_area(&doc, strip));
    click(&mut doc, at);
    run(&mut ui, &mut doc);
    assert!(close(c.peek(), [0.5625, 0.75, 0.75, 1.0]), "{:?}", c.peek());
}

/// A slider in a scaled container scrolled down sets the value under the pointer: its track is read in its own
/// box, through the scroll and the scale.
#[test]
fn a_slider_scaled_and_scrolled_sets_the_value_under_the_pointer() {
    let (mut doc, mut ui) = mounted();
    doc.set_stylesheet(
        "zoom",
        "#ui { height: 200px; overflow: auto; transform: scale(1.5); transform-origin: 0 0 } \
         .sp-slider { margin-top: 300px }",
    );
    let v = ui.var(0.0f32);
    let root = ui.root();
    let node = ui.slider(&mut doc, root, "Speed", &v, 0.0..=100.0);
    run(&mut ui, &mut doc);
    assert!(doc.scroll_by(root, (0.0, 200.0)));
    run(&mut ui, &mut doc);
    let track = Made::find(&doc, node, &c::SLIDER).handle.unwrap();
    let r = hit_area(&doc, track);
    let element = doc.element_rect(track).unwrap();
    assert!(
        (r.w - 1.5 * element.w).abs() < 1.0,
        "drawn half again its size: {r:?} for {element:?}"
    );
    let y = r.y + r.h / 2.0;
    drag(&mut ui, &mut doc, (r.x + r.w / 4.0, y), (r.x + r.w * 0.75, y));
    assert!((v.peek() - 75.0).abs() < 1.0, "{}", v.peek());
    click(&mut doc, (r.x + r.w / 4.0, y));
    run(&mut ui, &mut doc);
    assert!((v.peek() - 25.0).abs() < 1.0, "{}", v.peek());
    // Dragged past its end, it stays at the end.
    drag(&mut ui, &mut doc, (r.x + r.w / 2.0, y), (r.right() + 40.0, y));
    assert_eq!(v.peek(), 100.0);
}
