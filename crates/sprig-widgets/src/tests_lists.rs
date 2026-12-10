//! Tests of colors, list boxes and tables: what input does to each, that every frame changed live draws as a
//! frame of the same page from scratch, and that a UI changed live draws as one built afresh with the same values.

use sprig_components::{self as c, Made};
use sprig_document::{Button, DisplayList, FocusFrom, Input, Key, KeyEvent, Modifiers, Pointer, User};

use super::tests_tools::{center, click, click_on, down, has_class, key, mounted, run, same, up, viewport};
use super::*;
use crate::basic::drawn_rect;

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

fn text_in(doc: &Document, n: NodeId) -> String {
    doc.tree()
        .descendants(n)
        .filter_map(|t| doc.tree().get(t)?.text())
        .collect()
}

fn hover(doc: &mut Document, (x, y): (f32, f32)) {
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(x, y)));
}

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

/// Holds Shift or Ctrl down, or lets them go.
fn hold(doc: &mut Document, mods: Modifiers) {
    doc.input(
        User::FIRST,
        Input::Key(KeyEvent::down("Unidentified", "").with_mods(mods)),
    );
}

/// Moves the pointer away and the focus off, and runs until what they showed has gone.
fn settle(ui: &mut Ui, doc: &mut Document) {
    hover(doc, (890.0, 590.0));
    doc.focus(User::FIRST, None, FocusFrom::Script);
    for _ in 0..3 {
        run(ui, doc);
    }
}

/// What a page built afresh by `build` draws.
fn fresh(build: impl FnOnce(&mut Ui, &mut Document)) -> DisplayList {
    let (mut doc, mut ui) = mounted();
    doc.set_stylesheet("sizes", ".sp-table { height: 240px; flex: none }");
    build(&mut ui, &mut doc);
    for _ in 0..3 {
        run(&mut ui, &mut doc);
    }
    doc.frame(viewport()).display_list
}

fn colors(ui: &mut Ui, doc: &mut Document, c: &Var<[f32; 4]>, tint: &Var<[f32; 3]>) -> (NodeId, NodeId) {
    let root = ui.root();
    (ui.color(doc, root, "Color", c), ui.color3(doc, root, "Tint", tint))
}

#[test]
fn colors_pick_from_the_square_the_strips_and_the_hex_code() {
    let (mut doc, mut ui) = mounted();
    let c = ui.var([0.5f32, 0.5, 0.5, 1.0]);
    let tint = ui.var([0.2f32, 0.4, 0.6]);
    let (node, tint_node) = colors(&mut ui, &mut doc, &c, &tint);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    let made = Made::find(&doc, node, &c::COLOR);
    let (swatch, popup) = (made.handle.unwrap(), made.body.unwrap());
    assert_eq!(text_in(&doc, made.value.unwrap()), "#808080FF");
    let tint_made = Made::find(&doc, tint_node, &c::COLOR);
    assert_eq!(text_in(&doc, tint_made.value.unwrap()), "#336699");
    click_on(&mut doc, swatch);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, popup, "open"));
    // The square's middle: half saturation, half value, the gray's hue kept (red's, 0).
    let square = one(&doc, popup, "sp-sv");
    click_on(&mut doc, square);
    run(&mut ui, &mut doc);
    assert!(close(c.peek(), [0.5, 0.25, 0.25, 1.0]), "{:?}", c.peek());
    // The hue strip's middle: cyan's hue.
    let strips = with_class(&doc, popup, "sp-strip");
    assert_eq!(strips.len(), 2);
    click_on(&mut doc, strips[0]);
    run(&mut ui, &mut doc);
    assert!(close(c.peek(), [0.25, 0.5, 0.5, 1.0]), "{:?}", c.peek());
    // Dragged to the square's right edge: full saturation.
    let r = drawn_rect(&doc, square).unwrap();
    let at = center(&doc, square);
    down(&mut doc, at, Button::Primary);
    run(&mut ui, &mut doc);
    hover(&mut doc, (r.x + r.w + 30.0, at.1));
    run(&mut ui, &mut doc);
    up(&mut doc, (r.x + r.w + 30.0, at.1), Button::Primary);
    run(&mut ui, &mut doc);
    assert!(close(c.peek(), [0.0, 0.5, 0.5, 1.0]), "{:?}", c.peek());
    // The opacity strip's middle.
    click_on(&mut doc, strips[1]);
    run(&mut ui, &mut doc);
    assert!((c.peek()[3] - 0.5).abs() < 0.01, "{:?}", c.peek());
    // A hex code typed: whole, it sets the color; left, the field shows the color; Escape closes the picker.
    let hex = with_class(&doc, popup, "sp-input").pop().unwrap();
    click_on(&mut doc, hex);
    run(&mut ui, &mut doc);
    key(&mut doc, Key::SelectAll);
    doc.input(User::FIRST, Input::Text("#FF8000"));
    run(&mut ui, &mut doc);
    assert!(close(c.peek(), [1.0, 0.5, 0.0, 1.0]), "{:?}", c.peek());
    doc.input(User::FIRST, Input::Text("8"));
    run(&mut ui, &mut doc);
    assert!(
        close(c.peek(), [1.0, 0.5, 0.0, 1.0]),
        "a code partway typed leaves it: {:?}",
        c.peek()
    );
    assert_eq!(doc.value(hex), Some("#FF80008"));
    click_on(&mut doc, square);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    let mut code = String::new();
    c::write_hex(c.peek(), true, &mut code);
    assert_eq!(doc.value(hex), Some(code.as_str()), "left, it shows the color");
    click_on(&mut doc, hex);
    run(&mut ui, &mut doc);
    key(&mut doc, Key::Escape);
    run(&mut ui, &mut doc);
    assert!(!has_class(&doc, popup, "open"));
    assert_eq!(text_in(&doc, made.value.unwrap()), code);
    // Set from outside, it shows the new color.
    c.set([1.0, 0.5, 0.0, 0.5]);
    run(&mut ui, &mut doc);
    assert_eq!(text_in(&doc, made.value.unwrap()), "#FF800080");
    assert_eq!(doc.value(hex), Some("#FF800080"));
    // What the closed colors draw is what a fresh page with the same colors draws.
    settle(&mut ui, &mut doc);
    let (cv, tv) = (c.peek(), tint.peek());
    let want = fresh(|ui, doc| {
        let (c, tint) = (ui.var(cv), ui.var(tv));
        colors(ui, doc, &c, &tint);
    });
    same(&doc.frame(viewport()).display_list, &want);
}

#[test]
fn colors_take_input_only_from_their_own_picker() {
    let (mut doc, mut ui) = mounted();
    let c = ui.var([0.5f32, 0.5, 0.5, 1.0]);
    let tint = ui.var([0.2f32, 0.4, 0.6]);
    let (node, tint_node) = colors(&mut ui, &mut doc, &c, &tint);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    // The second one (with no opacity) opens alone, with no opacity strip.
    let swatch = one(&doc, tint_node, "sp-swatch");
    click_on(&mut doc, swatch);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, one(&doc, tint_node, "sp-popup"), "open"));
    assert!(!has_class(&doc, one(&doc, node, "sp-popup"), "open"));
    assert_eq!(with_class(&doc, tint_node, "sp-strip").len(), 1);
    let square = one(&doc, tint_node, "sp-sv");
    let r = drawn_rect(&doc, square).unwrap();
    // The square's top-right corner: the color at full saturation and value.
    click(&mut doc, (r.x + r.w - 0.5, r.y + 0.5));
    run(&mut ui, &mut doc);
    assert_eq!(c.peek(), [0.5, 0.5, 0.5, 1.0]);
    let t = tint.peek();
    assert!(t[2] > 0.99 && t[0] < 0.01, "{t:?}");
}

const ITEMS: [&str; 5] = ["Ant", "Bee", "Cat", "Dog", "Eel"];

fn lists(ui: &mut Ui, doc: &mut Document, one_of: &Var<usize>, many: &Var<Vec<bool>>) -> (NodeId, NodeId) {
    let root = ui.root();
    (
        ui.list_box(doc, root, "One", one_of, &ITEMS),
        ui.list_box_multi(doc, root, "Many", many, &ITEMS),
    )
}

#[test]
fn list_boxes_choose_one_or_many() {
    let (mut doc, mut ui) = mounted();
    let one_of = ui.var(usize::MAX);
    let many = ui.var(vec![false; 5]);
    let (single, multi) = lists(&mut ui, &mut doc, &one_of, &many);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    let rows = |doc: &Document, n| with_class(doc, n, "sp-option");
    let on = |doc: &Document, n| -> Vec<bool> { rows(doc, n).iter().map(|&r| has_class(doc, r, "on")).collect() };
    assert_eq!(on(&doc, single), [false; 5]);
    // One: a click chooses, and the keys move the choice and the focus.
    let r = rows(&doc, single);
    click_on(&mut doc, r[1]);
    run(&mut ui, &mut doc);
    assert_eq!(one_of.peek(), 1);
    assert_eq!(on(&doc, single), [false, true, false, false, false]);
    key(&mut doc, Key::Down);
    run(&mut ui, &mut doc);
    assert_eq!(one_of.peek(), 2);
    assert_eq!(on(&doc, single), [false, false, true, false, false]);
    run(&mut ui, &mut doc);
    assert_eq!(doc.focused(User::FIRST), Some(r[2]));
    key(&mut doc, Key::End);
    run(&mut ui, &mut doc);
    assert_eq!(one_of.peek(), 4);
    // Many: a click, a Shift-click, a Ctrl-click, and Shift and an arrow key.
    let r = rows(&doc, multi);
    click_on(&mut doc, r[1]);
    run(&mut ui, &mut doc);
    assert_eq!(many.peek(), [false, true, false, false, false]);
    hold(&mut doc, Modifiers::new(true, false, false, false));
    click_on(&mut doc, r[3]);
    run(&mut ui, &mut doc);
    assert_eq!(many.peek(), [false, true, true, true, false]);
    hold(&mut doc, Modifiers::new(false, true, false, false));
    click_on(&mut doc, r[2]);
    run(&mut ui, &mut doc);
    assert_eq!(many.peek(), [false, true, false, true, false]);
    hold(&mut doc, Modifiers::NONE);
    run(&mut ui, &mut doc);
    for down in [true, false] {
        doc.input(
            User::FIRST,
            Input::Nav {
                key: Key::Down,
                down,
                shift: true,
            },
        );
    }
    run(&mut ui, &mut doc);
    assert_eq!(
        many.peek(),
        [false, false, true, true, false],
        "from the anchor, the row Ctrl clicked"
    );
    assert_eq!(on(&doc, multi), many.peek());
    run(&mut ui, &mut doc);
    assert_eq!(doc.focused(User::FIRST), Some(r[3]));
    // A fresh page with the same choices draws the same.
    settle(&mut ui, &mut doc);
    let (o, m) = (one_of.peek(), many.peek());
    let want = fresh(|ui, doc| {
        let (o, m) = (ui.var(o), ui.var(m));
        lists(ui, doc, &o, &m);
    });
    same(&doc.frame(viewport()).display_list, &want);
}

/// A table of numbers: the number, its remainder by 7 (sorted by it, then the number), and its remainder by 3.
fn grid(ui: &mut Ui, doc: &mut Document, rows: &Var<Vec<u32>>, vars: &TableVars) -> NodeId {
    let root = ui.root();
    ui.table(
        doc,
        root,
        rows,
        vars,
        |r, c, out| {
            use std::fmt::Write;
            _ = match c {
                0 => write!(out, "{r}"),
                1 => write!(out, "{}", r % 7),
                _ => write!(out, "size {}", r % 3),
            };
        },
        |a, b, c| match c {
            0 => a.cmp(b),
            _ => (a % 7).cmp(&(b % 7)).then(a.cmp(b)),
        },
    )
}

fn columns() -> Vec<Column> {
    vec![
        Column::new("Name", 120.0),
        Column::new("Kind", 80.0),
        Column::new("Size", 60.0).unsorted(),
    ]
}

/// The texts of a table's cells drawn in view, row by row, top to bottom.
fn shown_rows(doc: &Document, table: NodeId) -> Vec<String> {
    let body = one(doc, table, "sp-tbody");
    let view = drawn_rect(doc, body).unwrap();
    let mut rows: Vec<(f32, String)> = with_class(doc, body, "sp-tr")
        .into_iter()
        .filter_map(|r| {
            let b = drawn_rect(doc, r)?;
            let style = doc.atoms().get("style").and_then(|a| doc.tree().element(r)?.attr(a));
            if style.is_some_and(|s| s.value.as_str().contains("visibility:hidden")) {
                return None;
            }
            let texts: Vec<String> = with_class(doc, r, "sp-td")
                .into_iter()
                .map(|t| text_in(doc, t))
                .collect();
            (b.y + b.h > view.y && b.y < view.y + view.h).then(|| (b.y, texts.join(" ")))
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, t)| t).collect()
}

#[test]
fn tables_sort_size_select_and_build_only_the_rows_in_view() {
    let (mut doc, mut ui) = mounted();
    doc.set_stylesheet("sizes", ".sp-table { height: 240px; flex: none }");
    let rows = ui.var((0..100_000u32).collect::<Vec<_>>());
    let vars = TableVars::new(&ui, columns());
    let table = grid(&mut ui, &mut doc, &rows, &vars);
    for _ in 0..3 {
        run(&mut ui, &mut doc);
    }
    let built = with_class(&doc, table, "sp-tr");
    assert!(built.len() < 14, "{} rows built", built.len());
    assert_eq!(shown_rows(&doc, table)[0], "0 0 size 0");
    // The cells take their columns' widths.
    let heads = with_class(&doc, table, "sp-th");
    let first = with_class(&doc, built[0], "sp-td");
    assert_eq!(drawn_rect(&doc, heads[0]).unwrap().w, 120.0);
    assert_eq!(drawn_rect(&doc, first[1]).unwrap().w, 80.0);
    // A heading's click sorts by its column, a second turns it; an unsorted column's does nothing.
    let names = with_class(&doc, table, "sp-th-name");
    click_on(&mut doc, names[1]);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert_eq!(
        vars.sort.peek(),
        Sort {
            column: Some(1),
            descending: false
        }
    );
    assert!(has_class(&doc, heads[1], "asc"));
    assert_eq!(shown_rows(&doc, table)[..2], ["0 0 size 0", "7 0 size 1"]);
    click_on(&mut doc, names[0]);
    run(&mut ui, &mut doc);
    click_on(&mut doc, names[0]);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert!(vars.sort.peek().descending && has_class(&doc, heads[0], "desc"));
    assert!(!has_class(&doc, heads[1], "asc"));
    assert_eq!(shown_rows(&doc, table)[0], "99999 4 size 0");
    click_on(&mut doc, names[2]);
    run(&mut ui, &mut doc);
    assert_eq!(vars.sort.peek().column, Some(0));
    // Its edge dragged, a column widens, and its cells with it.
    let grip = one(&doc, heads[1], "sp-grip");
    let at = center(&doc, grip);
    down(&mut doc, at, Button::Primary);
    run(&mut ui, &mut doc);
    hover(&mut doc, (at.0 + 30.0, at.1));
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, heads[1], "held"));
    up(&mut doc, (at.0 + 30.0, at.1), Button::Primary);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert!(!has_class(&doc, heads[1], "held"));
    assert_eq!(vars.columns.with(|c| c[1].width), 110.0);
    assert_eq!(drawn_rect(&doc, first[1]).unwrap().w, 110.0);
    // A press on a row selects the row it shows, wherever the sort puts it.
    let third = with_class(&doc, table, "sp-tr")
        .into_iter()
        .find(|&r| text_in(&doc, r).starts_with("99997"))
        .unwrap();
    click_on(&mut doc, third);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert_eq!(vars.selected.peek(), Some(99_997));
    assert!(has_class(&doc, third, "on"));
    // A fresh page of the same table draws the same.
    settle(&mut ui, &mut doc);
    let (cols, sort, sel) = (vars.columns.peek(), vars.sort.peek(), vars.selected.peek());
    let want = fresh(|ui, doc| {
        let rows = ui.var((0..100_000u32).collect::<Vec<_>>());
        let v = TableVars::new(ui, cols);
        v.sort.set(sort);
        v.selected.set(sel);
        grid(ui, doc, &rows, &v);
    });
    same(&doc.frame(viewport()).display_list, &want);
    // Scrolled far down, it builds the rows there, and no more.
    let body = one(&doc, table, "sp-tbody");
    let line = drawn_rect(&doc, third).unwrap().h;
    doc.scroll_to(body, (0.0, line * 50_000.0));
    for _ in 0..3 {
        run(&mut ui, &mut doc);
    }
    let shown = shown_rows(&doc, table);
    assert!(shown[0].starts_with("49999 "), "{shown:?}");
    assert!(with_class(&doc, table, "sp-tr").len() < 14);
    // Fewer rows than it's scrolled past: it keeps to what's left, sorted.
    rows.set(vec![5, 1, 9]);
    for _ in 0..3 {
        run(&mut ui, &mut doc);
    }
    assert_eq!(shown_rows(&doc, table), ["9 2 size 0", "5 5 size 2", "1 1 size 1"]);
}

/// The macro's colors and list boxes build what their calls do.
#[test]
fn the_macro_builds_colors_and_list_boxes_as_their_calls_do() {
    let build = |by_macro: bool| {
        fresh(move |ui, doc| {
            let root = ui.root();
            let names = ["A", "B"];
            let (c, tint) = (ui.var([1.0f32, 0.5, 0.0, 1.0]), ui.var([0.1f32, 0.2, 0.3]));
            let (one_of, many) = (ui.var(1usize), ui.var(vec![true, false]));
            if by_macro {
                ui! { ui, doc, root; [c, tint, one_of, many]
                    color("Color", c)
                    color3("Tint", tint)
                    list_box("One", one_of, names)
                    list_box_multi("Many", many, names)
                }
            } else {
                ui.color(doc, root, "Color", &c);
                ui.color3(doc, root, "Tint", &tint);
                ui.list_box(doc, root, "One", &one_of, &names);
                ui.list_box_multi(doc, root, "Many", &many, &names);
            }
        })
    };
    same(&build(true), &build(false));
}

/// What a part of the tree built goes when it does: colors' popups, list boxes and tables' ticks.
#[test]
fn colors_lists_and_tables_leave_nothing_behind() {
    let (mut doc, mut ui) = mounted();
    doc.set_stylesheet("sizes", ".sp-table { height: 240px; flex: none }");
    let base = ui.counts();
    let shown = ui.var(true);
    let root = ui.root();
    let s = shown.clone();
    ui.show_if(
        &mut doc,
        root,
        move || s.get(),
        move |ui, doc, _| {
            let (c, tint) = (ui.var([1.0f32, 0.5, 0.0, 1.0]), ui.var([0.1f32, 0.2, 0.3]));
            colors(ui, doc, &c, &tint);
            let (one_of, many) = (ui.var(0usize), ui.var(vec![false; 5]));
            lists(ui, doc, &one_of, &many);
            let rows = ui.var((0..1000u32).collect::<Vec<_>>());
            let vars = TableVars::new(ui, columns());
            grid(ui, doc, &rows, &vars);
        },
    );
    for _ in 0..3 {
        run(&mut ui, &mut doc);
    }
    assert!(!ui.ticks.is_empty() && !ui.popups.list.is_empty());
    shown.set(false);
    run(&mut ui, &mut doc);
    let (b, h, s) = ui.counts();
    assert_eq!((b, h, s), (base.0 + 1, base.1, base.2));
    assert!(ui.ticks.is_empty() && ui.popups.list.is_empty());
    assert_eq!(doc.tree().children(root).count(), 1, "only the anchor");
}
