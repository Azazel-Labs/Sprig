//! Tests of colors, list boxes and tables: what input does to each, and that every frame changed live draws as a
//! frame of the same page from scratch.

use sprig_document::{Button, Input, KeyEvent, Modifiers, User};

use super::tests_tools::{center, click, click_on, down, has_class, hover, key, mounted, same, up, update};
use super::*;

/// The elements in `root` (or it) with class `class`, in document order.
fn with_class(doc: &Document, root: NodeId, class: &str) -> Vec<NodeId> {
    std::iter::once(root)
        .chain(doc.tree().descendants(root))
        .filter(|&n| has_class(doc, n, class))
        .collect()
}

fn one(doc: &Document, root: NodeId, class: &str) -> NodeId {
    let all = with_class(doc, root, class);
    assert_eq!(all.len(), 1, "{class}");
    all[0]
}

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

/// Builds a color and a color with no opacity, and updates the page: returns the first's element.
fn colors(doc: &mut Document, cx: &mut Context, c: &mut [f32; 4], tint: &mut [f32; 3]) -> NodeId {
    let node = cx.frame(doc, |ui| {
        let n = ui.color("Color", c).node();
        ui.color3("Tint", tint);
        n
    });
    update(doc);
    node
}

/// Holds Shift or Ctrl down, or lets them go.
fn hold(doc: &mut Document, mods: Modifiers) {
    doc.input(
        User::FIRST,
        Input::Key(KeyEvent::down("Unidentified", "").with_mods(mods)),
    );
}

#[test]
fn colors_pick_from_the_square_the_strips_and_the_hex_code() {
    let (mut doc, mut cx) = mounted();
    let (mut c, mut tint) = ([0.5, 0.5, 0.5, 1.0], [0.2, 0.4, 0.6]);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    let node = colors(&mut doc, &mut cx, &mut c, &mut tint);
    let swatch = one(&doc, node, "sp-swatch");
    let popup = one(&doc, node, "sp-popup");
    assert!(
        with_class(&doc, popup, "sp-sv").is_empty(),
        "a closed picker builds nothing"
    );
    click_on(&mut doc, swatch);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    assert!(has_class(&doc, popup, "open"));
    // The square's middle: half saturation, half value, the gray's hue kept (red's, 0).
    let square = one(&doc, popup, "sp-sv");
    click_on(&mut doc, square);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    assert!(close(c, [0.5, 0.25, 0.25, 1.0]), "{c:?}");
    // The hue strip's middle: cyan's hue.
    let strips = with_class(&doc, popup, "sp-strip");
    assert_eq!(strips.len(), 2);
    click_on(&mut doc, strips[0]);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    assert!(close(c, [0.25, 0.5, 0.5, 1.0]), "{c:?}");
    // Dragged to the square's right edge: full saturation.
    let r = doc.drawn_rect(square).unwrap();
    let at = center(&doc, square);
    down(&mut doc, at, Button::Primary);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    hover(&mut doc, (r.x + r.w + 30.0, at.1));
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    up(&mut doc, (r.x + r.w + 30.0, at.1));
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    assert!(close(c, [0.0, 0.5, 0.5, 1.0]), "{c:?}");
    // The opacity strip's middle.
    click_on(&mut doc, strips[1]);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    assert!((c[3] - 0.5).abs() < 0.01, "{c:?}");
    // A hex code typed: whole, it sets the color; Escape closes the picker.
    let hex = with_class(&doc, popup, "sp-input").pop().unwrap();
    click_on(&mut doc, hex);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    key(&mut doc, Key::SelectAll);
    doc.input(User::FIRST, Input::Text("#FF8000"));
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    assert!(close(c, [1.0, 0.5, 0.0, 1.0]), "{c:?}");
    doc.input(User::FIRST, Input::Text("8"));
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    assert!(close(c, [1.0, 0.5, 0.0, 1.0]), "a code partway typed leaves it: {c:?}");
    doc.input(User::FIRST, Input::Text("0"));
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    assert!(close(c, [1.0, 0.5, 0.0, 0.5]), "{c:?}");
    assert_eq!(doc.value(hex), Some("#FF800080"));
    key(&mut doc, Key::Escape);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    assert!(!has_class(&doc, popup, "open"));
    let value = one(&doc, swatch, "sp-value");
    let shown: String = doc
        .tree()
        .descendants(value)
        .filter_map(|n| doc.tree().get(n)?.text())
        .collect();
    assert_eq!(shown, "#FF800080");
    // What the closed colors draw is what a fresh page with the same colors draws.
    hover(&mut doc, (890.0, 590.0));
    for _ in 0..2 {
        colors(&mut doc, &mut cx, &mut c, &mut tint);
    }
    let (mut fresh, mut fcx) = mounted();
    let (mut c2, mut t2) = (c, tint);
    for _ in 0..3 {
        colors(&mut fresh, &mut fcx, &mut c2, &mut t2);
    }
    same(
        &doc.current().unwrap().display_list,
        &fresh.current().unwrap().display_list,
    );
}

#[test]
fn colors_take_input_only_from_their_own_picker() {
    let (mut doc, mut cx) = mounted();
    let (mut c, mut tint) = ([0.5, 0.5, 0.5, 1.0], [0.2, 0.4, 0.6]);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    let node = colors(&mut doc, &mut cx, &mut c, &mut tint);
    // The second one (with no opacity) opens alone, with no opacity strip.
    let tint_node = doc.tree().get(node).unwrap().next_sibling().unwrap();
    let swatch = one(&doc, tint_node, "sp-swatch");
    click_on(&mut doc, swatch);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    assert!(has_class(&doc, one(&doc, tint_node, "sp-popup"), "open"));
    assert!(!has_class(&doc, one(&doc, node, "sp-popup"), "open"));
    assert_eq!(with_class(&doc, tint_node, "sp-strip").len(), 1);
    let square = one(&doc, tint_node, "sp-sv");
    let r = doc.drawn_rect(square).unwrap();
    // The square's top-right corner: the color at full saturation and value.
    click(&mut doc, (r.x + r.w - 0.5, r.y + 0.5));
    colors(&mut doc, &mut cx, &mut c, &mut tint);
    assert_eq!(c, [0.5, 0.5, 0.5, 1.0]);
    assert!(tint[2] > 0.99 && tint[0] < 0.01, "{tint:?}");
}

#[test]
fn list_boxes_choose_one_or_many() {
    let (mut doc, mut cx) = mounted();
    let items = ["Ant", "Bee", "Cat", "Dog", "Eel"];
    let (mut one_of, mut many) = (usize::MAX, vec![false; 5]);
    let changes = std::cell::Cell::new(0);
    let build = |doc: &mut Document, cx: &mut Context, one_of: &mut usize, many: &mut Vec<bool>| {
        let nodes = cx.frame(doc, |ui| {
            let a = ui.list_box("One", one_of, &items);
            let b = ui.list_box_multi("Many", many, &items);
            changes.set(changes.get() + usize::from(a.changed()) + usize::from(b.changed()));
            (a.node(), b.node())
        });
        update(doc);
        nodes
    };
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    let (single, multi) = build(&mut doc, &mut cx, &mut one_of, &mut many);
    let rows = |doc: &Document, n| with_class(doc, n, "sp-option");
    let on = |doc: &Document, n| -> Vec<bool> { rows(doc, n).iter().map(|&r| has_class(doc, r, "on")).collect() };
    assert_eq!(on(&doc, single), [false; 5]);
    // One: a click chooses, and the keys move the choice and the focus.
    let r = rows(&doc, single);
    click_on(&mut doc, r[1]);
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    assert_eq!(one_of, 1);
    assert_eq!(on(&doc, single), [false, true, false, false, false]);
    key(&mut doc, Key::Down);
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    assert_eq!(one_of, 2);
    assert_eq!(
        on(&doc, single),
        [false, false, true, false, false],
        "shown the frame the key came"
    );
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    assert_eq!(doc.focused(User::FIRST), Some(r[2]));
    key(&mut doc, Key::End);
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    assert_eq!(one_of, 4);
    assert_eq!(changes.get(), 3);
    // Many: a click, a Shift-click, a Ctrl-click, and Shift and an arrow key.
    let r = rows(&doc, multi);
    click_on(&mut doc, r[1]);
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    assert_eq!(many, [false, true, false, false, false]);
    hold(&mut doc, Modifiers::new(true, false, false, false));
    click_on(&mut doc, r[3]);
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    assert_eq!(many, [false, true, true, true, false]);
    hold(&mut doc, Modifiers::new(false, true, false, false));
    click_on(&mut doc, r[2]);
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    assert_eq!(many, [false, true, false, true, false]);
    hold(&mut doc, Modifiers::NONE);
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    doc.input(
        User::FIRST,
        Input::Nav {
            key: Key::Down,
            down: true,
            shift: true,
        },
    );
    doc.input(
        User::FIRST,
        Input::Nav {
            key: Key::Down,
            down: false,
            shift: true,
        },
    );
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    assert_eq!(
        many,
        [false, false, true, true, false],
        "from the anchor, the row Ctrl clicked"
    );
    assert_eq!(on(&doc, multi), many);
    // A fresh page with the same choices draws the same (once the focus the key moved has landed, and gone).
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    assert_eq!(doc.focused(User::FIRST), Some(r[3]));
    hover(&mut doc, (890.0, 590.0));
    doc.focus(User::FIRST, None, FocusFrom::Script);
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    build(&mut doc, &mut cx, &mut one_of, &mut many);
    let (mut fresh, mut fcx) = mounted();
    let (mut o2, mut m2) = (one_of, many.clone());
    for _ in 0..3 {
        build(&mut fresh, &mut fcx, &mut o2, &mut m2);
    }
    same(
        &doc.current().unwrap().display_list,
        &fresh.current().unwrap().display_list,
    );
}

/// What a test table shows and edits.
struct Grid {
    columns: Vec<Column>,
    sort: Sort,
    selected: Option<usize>,
    rows: usize,
}

impl Grid {
    fn new() -> Grid {
        Grid {
            columns: vec![
                Column::new("Name", 120.0),
                Column::new("Kind", 80.0),
                Column::new("Size", 60.0).unsorted(),
            ],
            sort: Sort::default(),
            selected: None,
            rows: 100_000,
        }
    }

    fn frame(&mut self, doc: &mut Document, cx: &mut Context) -> NodeId {
        let n = cx.frame(doc, |ui| {
            ui.table(
                "grid",
                &mut self.columns,
                &mut self.sort,
                self.rows,
                &mut self.selected,
                |ui, r, c| {
                    ui.text(format_args!("{r}:{c}"));
                },
            )
            .node()
        });
        update(doc);
        n
    }
}

fn table_page() -> (Document, Context) {
    let (mut doc, cx) = mounted();
    doc.set_stylesheet("sizes", ".sp-table { height: 240px; flex: none }");
    (doc, cx)
}

/// The texts of a table's cells drawn in view, row by row.
fn shown_rows(doc: &Document, table: NodeId) -> Vec<String> {
    let body = one(doc, table, "sp-tbody");
    let view = doc.drawn_rect(body).unwrap();
    with_class(doc, body, "sp-tr")
        .into_iter()
        .filter(|&r| {
            doc.drawn_rect(r)
                .is_some_and(|b| b.y + b.h > view.y && b.y < view.y + view.h)
        })
        .map(|r| {
            let texts: Vec<String> = with_class(doc, r, "sp-text")
                .into_iter()
                .map(|t| {
                    doc.tree()
                        .descendants(t)
                        .filter_map(|n| doc.tree().get(n)?.text())
                        .collect()
                })
                .collect();
            texts.join(" ")
        })
        .collect()
}

#[test]
fn tables_sort_size_select_and_build_only_the_rows_in_view() {
    let (mut doc, mut cx) = table_page();
    let mut g = Grid::new();
    g.frame(&mut doc, &mut cx);
    let table = g.frame(&mut doc, &mut cx);
    g.frame(&mut doc, &mut cx);
    let rows = with_class(&doc, table, "sp-tr");
    assert!(rows.len() < 14, "{} rows built", rows.len());
    let shown = shown_rows(&doc, table);
    assert_eq!(shown[0], "0:0 0:1 0:2");
    // The cells take their columns' widths.
    let heads = with_class(&doc, table, "sp-th");
    let first = with_class(&doc, rows[0], "sp-td");
    assert_eq!(doc.drawn_rect(heads[0]).unwrap().w, 120.0);
    assert_eq!(doc.drawn_rect(first[1]).unwrap().w, 80.0);
    // A heading's click sorts by its column, a second turns it; an unsorted column's does nothing.
    let names = with_class(&doc, table, "sp-th-name");
    click_on(&mut doc, names[0]);
    g.frame(&mut doc, &mut cx);
    assert_eq!(
        g.sort,
        Sort {
            column: Some(0),
            descending: false
        }
    );
    assert!(has_class(&doc, heads[0], "asc"));
    click_on(&mut doc, names[0]);
    g.frame(&mut doc, &mut cx);
    assert!(g.sort.descending && has_class(&doc, heads[0], "desc"));
    click_on(&mut doc, names[2]);
    g.frame(&mut doc, &mut cx);
    assert_eq!(g.sort.column, Some(0));
    // Its edge dragged, a column widens, and its cells with it.
    let grip = one(&doc, heads[1], "sp-grip");
    let at = center(&doc, grip);
    down(&mut doc, at, Button::Primary);
    g.frame(&mut doc, &mut cx);
    hover(&mut doc, (at.0 + 30.0, at.1));
    g.frame(&mut doc, &mut cx);
    assert!(has_class(&doc, heads[1], "held"));
    up(&mut doc, (at.0 + 30.0, at.1));
    g.frame(&mut doc, &mut cx);
    g.frame(&mut doc, &mut cx);
    assert_eq!(g.columns[1].width, 110.0);
    assert_eq!(doc.drawn_rect(first[1]).unwrap().w, 110.0);
    // A press on a row selects it.
    let rows = with_class(&doc, table, "sp-tr");
    click_on(&mut doc, rows[2]);
    g.frame(&mut doc, &mut cx);
    assert_eq!(g.selected, Some(2));
    assert!(has_class(&doc, rows[2], "on"));
    // A fresh page of the same table draws the same.
    hover(&mut doc, (890.0, 590.0));
    g.frame(&mut doc, &mut cx);
    let (mut fresh, mut fcx) = table_page();
    let mut f = Grid {
        columns: g.columns.clone(),
        sort: g.sort,
        selected: g.selected,
        rows: g.rows,
    };
    for _ in 0..3 {
        f.frame(&mut fresh, &mut fcx);
    }
    same(
        &doc.current().unwrap().display_list,
        &fresh.current().unwrap().display_list,
    );
    // Scrolled far down, it builds the rows there, and no more.
    let body = one(&doc, table, "sp-tbody");
    doc.scroll_to(body, (0.0, 24.0 * 50_000.0));
    for _ in 0..3 {
        g.frame(&mut doc, &mut cx);
    }
    let shown = shown_rows(&doc, table);
    assert!(shown[0].starts_with("50000:0"), "{shown:?}");
    assert!(with_class(&doc, table, "sp-tr").len() < 14);
    // Fewer rows than it's scrolled past: it keeps to what's left.
    g.rows = 3;
    for _ in 0..3 {
        g.frame(&mut doc, &mut cx);
    }
    assert_eq!(shown_rows(&doc, table), ["0:0 0:1 0:2", "1:0 1:1 1:2", "2:0 2:1 2:2"]);
}

/// A picker near the bottom of the page opens above its button from the first frame it's seen: it isn't shown
/// below, where it doesn't fit, before its size is known.
#[test]
fn a_popup_without_room_below_is_first_seen_above() {
    let (mut doc, mut cx) = mounted();
    let mut color = [0.9, 0.4, 0.2, 1.0];
    let mut run = |doc: &mut Document, cx: &mut Context| {
        let mut node = None;
        cx.frame(doc, |ui| {
            ui.space(540.0);
            node = Some(ui.color("Color", &mut color).node());
        });
        update(doc);
        node.unwrap()
    };
    let node = run(&mut doc, &mut cx);
    let chip = doc.drawn_rect(node).unwrap();
    let popup = one(&doc, node, "sp-popup");
    let swatch = one(&doc, node, "sp-swatch");
    click_on(&mut doc, swatch);
    for f in 0..4 {
        run(&mut doc, &mut cx);
        assert!(has_class(&doc, popup, "open"), "frame {f}");
        if has_class(&doc, popup, "sp-placing") {
            assert_eq!(f, 0, "kept hidden past its first frame");
            continue;
        }
        let r = doc.drawn_rect(popup).unwrap();
        assert!(r.h > 100.0, "frame {f}: {r:?}");
        assert!(
            r.bottom() <= chip.y + 1.0,
            "frame {f}: seen at {r:?}, the button at {chip:?}"
        );
    }
}
