use sprig_dom::ElementState;

use super::*;
use crate::focus::FocusFrom;
use crate::input::{Button, Input, KeyEvent, Pointer};
use crate::{Document, Viewport};

const U: User = User::FIRST;

fn viewport() -> Viewport {
    Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: false,
    }
}

/// Makes a change, brings the frame up to date and checks it against a fresh one.
fn step<T>(doc: &mut Document, change: impl FnOnce(&mut Document) -> T) -> T {
    let out = change(doc);
    let damage = doc.update(viewport());
    let live = doc.current().unwrap().display_list.clone();
    let fresh = doc.frame(viewport()).display_list;
    assert_eq!(live, fresh, "after {damage:?}");
    out
}

fn id(doc: &Document, id: &str) -> NodeId {
    doc.element_by_id(id).unwrap()
}

/// Holds a modifier key down (`down`) or lets it go.
fn hold(doc: &mut Document, key: &str, down: bool) {
    let code = format!("{key}Left");
    let mut e = KeyEvent::down(key, &code);
    e.down = down;
    if !down {
        e.mods = doc.modifiers(U);
    }
    doc.input(U, Input::Key(e));
}

fn click(doc: &mut Document, node: NodeId) -> KeyOutcome {
    let r = doc.drawn_rect(node).unwrap();
    let p = Pointer::mouse(r.x + r.w / 2.0, r.y + r.h / 2.0);
    doc.input(U, Input::PointerMove(p));
    doc.input(
        U,
        Input::PointerDown {
            pointer: p,
            button: Button::Primary,
        },
    );
    doc.input(
        U,
        Input::PointerUp {
            pointer: p,
            button: Button::Primary,
        },
    )
    .outcome
}

/// List box `node`'s `sprig-list`.
fn list_of(doc: &Document, node: NodeId) -> NodeId {
    doc.tree()
        .children(node)
        .find(|&c| doc.tag_name(c) == Some("sprig-list"))
        .unwrap()
}

/// The `sprig-option` standing for `option` in its list box.
fn mirror(doc: &Document, option: NodeId) -> NodeId {
    doc.selects
        .list
        .iter()
        .find_map(|s| s.mirrors.iter().find(|(o, _)| *o == option).map(|&(_, m)| m))
        .unwrap()
}

fn has(doc: &Document, node: NodeId, state: ElementState) -> bool {
    doc.tree().get(node).unwrap().state.contains(state)
}

fn active(doc: &Document, node: NodeId) -> bool {
    doc.tree()
        .element(node)
        .unwrap()
        .classes
        .iter()
        .any(|&c| doc.atoms.name(c) == "active")
}

fn picked(doc: &Document, node: NodeId) -> Vec<String> {
    doc.selected_options(node)
        .iter()
        .map(|&o| doc.option_value(o))
        .collect()
}

const PAGE: &str = r#"<html><head><style>
    body { margin: 0 }
    select { width: 120px }
    option:checked { color: red }
</style></head><body>
    <select id="m" multiple size="8">
        <option id="a" selected>A</option>
        <option id="b">B</option>
        <option id="c" disabled>C</option>
        <optgroup label="More"><option id="d" selected>D</option><option id="e">E</option></optgroup>
        <option id="f">F</option>
    </select>
    <select id="z" size="3"><option disabled>Off</option><option id="y">Y</option><option>X</option></select>
    <select id="n" multiple><option>One</option></select>
</body></html>"#;

#[test]
fn list_boxes_show_their_options() {
    let mut doc = Document::from_html("list.html", PAGE);
    step(&mut doc, |_| ());
    let (m, z, n) = (id(&doc, "m"), id(&doc, "z"), id(&doc, "n"));
    let parts: Vec<&str> = doc
        .tree()
        .children(m)
        .filter_map(|c| doc.tag_name(c).filter(|t| t.starts_with("sprig-")))
        .collect();
    assert_eq!(parts, ["sprig-list"]);
    // `multiple` chooses what's `selected`, none by default; another, as a drop-down does.
    assert_eq!(picked(&doc, m), ["A", "D"]);
    assert_eq!(doc.value(m), Some("A"));
    assert_eq!(picked(&doc, n), Vec::<String>::new());
    assert_eq!(doc.value(n), Some(""));
    assert_eq!(picked(&doc, z), ["Y"]);
    assert!(has(&doc, mirror(&doc, id(&doc, "d")), ElementState::CHECKED));
    assert!(!has(&doc, mirror(&doc, id(&doc, "b")), ElementState::CHECKED));
    // 4 rows tall by default, `size` otherwise; the rest scroll.
    let row = doc.drawn_rect(mirror(&doc, id(&doc, "a"))).unwrap().h;
    let tall = |node| doc.drawn_rect(list_of(&doc, node)).unwrap().h;
    for (node, rows) in [(n, 4.0), (z, 3.0), (m, 8.0)] {
        // Within a fifth of a pixel a row: a line is never shorter than the font's extents yet (G15), a
        // little over the 1.2em the height is set from.
        assert!(
            (tall(node) - (rows * row + 2.0)).abs() < rows * 0.2,
            "{} vs {row}",
            tall(node)
        );
    }
}

#[test]
fn clicks_choose_with_ctrl_and_shift() {
    let mut doc = Document::from_html("list.html", PAGE);
    step(&mut doc, |_| ());
    let m = id(&doc, "m");
    let mirror_of = |doc: &Document, i: &str| mirror(doc, id(doc, i));
    let b = mirror_of(&doc, "b");
    assert_eq!(step(&mut doc, |d| click(d, b)), KeyOutcome::Edited(m));
    assert_eq!(picked(&doc, m), ["B"]);
    assert_eq!(step(&mut doc, |d| click(d, b)), KeyOutcome::Pressed);
    // Ctrl adds or lets go.
    hold(&mut doc, "Control", true);
    let e = mirror_of(&doc, "e");
    step(&mut doc, |d| click(d, e));
    assert_eq!(picked(&doc, m), ["B", "E"]);
    step(&mut doc, |d| click(d, b));
    assert_eq!(picked(&doc, m), ["E"]);
    hold(&mut doc, "Control", false);
    // Shift chooses from the last clicked, skipping disabled ones.
    hold(&mut doc, "Shift", true);
    let f = mirror_of(&doc, "f");
    step(&mut doc, |d| click(d, f));
    assert_eq!(picked(&doc, m), ["B", "D", "E", "F"]);
    hold(&mut doc, "Shift", false);
    // A disabled option isn't chosen.
    let c = mirror_of(&doc, "c");
    assert_eq!(step(&mut doc, |d| click(d, c)), KeyOutcome::Pressed);
    assert_eq!(picked(&doc, m), ["B", "D", "E", "F"]);
    assert!(has(&doc, id(&doc, "d"), ElementState::CHECKED));
    // One that isn't `multiple` chooses one.
    let z = id(&doc, "z");
    hold(&mut doc, "Control", true);
    let x = doc.selected_options(z)[0];
    let next = doc.tree().node(x).next_sibling().unwrap();
    let next = mirror(&doc, next);
    assert_eq!(step(&mut doc, |d| click(d, next)), KeyOutcome::Edited(z));
    assert_eq!(picked(&doc, z), ["X"]);
}

#[test]
fn keys_move_and_choose() {
    let mut doc = Document::from_html("list.html", PAGE);
    step(&mut doc, |_| ());
    let m = id(&doc, "m");
    doc.focus(U, Some(m), FocusFrom::Keyboard);
    // The arrows choose one, from the first chosen; Shift extends from the last chosen alone.
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Down, false)),
        KeyOutcome::Edited(m)
    );
    assert_eq!(picked(&doc, m), ["B"]);
    assert!(active(&doc, mirror(&doc, id(&doc, "b"))));
    step(&mut doc, |d| d.key_down(U, Key::Down, true));
    step(&mut doc, |d| d.key_down(U, Key::Down, true));
    assert_eq!(picked(&doc, m), ["B", "D", "E"]);
    // Ctrl moves the keys only, and Space adds or lets go.
    hold(&mut doc, "Control", true);
    assert_eq!(step(&mut doc, |d| d.key_down(U, Key::End, false)), KeyOutcome::Pressed);
    assert!(active(&doc, mirror(&doc, id(&doc, "f"))));
    assert!(!active(&doc, mirror(&doc, id(&doc, "e"))));
    hold(&mut doc, "Control", false);
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Space, false)),
        KeyOutcome::Edited(m)
    );
    assert_eq!(picked(&doc, m), ["B", "D", "E", "F"]);
    step(&mut doc, |d| d.key_down(U, Key::Space, false));
    assert_eq!(picked(&doc, m), ["B", "D", "E"]);
    // Ctrl+A chooses all but the disabled.
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::SelectAll, false)),
        KeyOutcome::Edited(m)
    );
    assert_eq!(picked(&doc, m), ["A", "B", "D", "E", "F"]);
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Home, false)),
        KeyOutcome::Edited(m)
    );
    assert_eq!(picked(&doc, m), ["A"]);
    // Tab isn't the list box's.
    assert!(matches!(
        step(&mut doc, |d| d.key_down(U, Key::Tab, false)),
        KeyOutcome::Focused(_)
    ));
}

#[test]
fn a_long_list_scrolls_to_the_keys() {
    let options: String = (0..30).map(|i| format!("<option>Item {i}</option>")).collect();
    let page = format!("<html><body style=\"margin: 0\"><select id=\"m\" multiple>{options}</select></body></html>");
    let mut doc = Document::from_html("list.html", &page);
    step(&mut doc, |_| ());
    let m = id(&doc, "m");
    doc.focus(U, Some(m), FocusFrom::Keyboard);
    step(&mut doc, |d| d.key_down(U, Key::End, false));
    let list = list_of(&doc, m);
    let last = doc.selected_options(m)[0];
    let (view, row) = (
        doc.drawn_rect(list).unwrap(),
        doc.drawn_rect(mirror(&doc, last)).unwrap(),
    );
    assert!(
        row.y >= view.y - 0.5 && row.bottom() <= view.bottom() + 0.5,
        "{row:?} in {view:?}"
    );
}

#[test]
fn options_and_shape_changes_are_taken_in() {
    let mut doc = Document::from_html("list.html", PAGE);
    step(&mut doc, |_| ());
    let m = id(&doc, "m");
    // Removing a chosen option lets it go; one added is there to choose.
    step(&mut doc, |d| d.remove(id(d, "a")).unwrap());
    assert_eq!(picked(&doc, m), ["D"]);
    let g = step(&mut doc, |d| {
        d.create_element(m, None, "option", &[("value", "g")]).unwrap()
    });
    step(&mut doc, |d| d.create_text(g, None, "G").unwrap());
    assert!(step(&mut doc, |d| d.set_option_selected(g, true)));
    assert_eq!(picked(&doc, m), ["D", "g"]);
    assert_eq!(doc.option_selected(g), Some(true));
    assert!(step(&mut doc, |d| d.set_option_selected(id(d, "d"), false)));
    assert_eq!(picked(&doc, m), ["g"]);
    // `selected` set on one adds it.
    step(&mut doc, |d| d.set_attr(id(d, "b"), "selected", Some("")));
    assert_eq!(picked(&doc, m), ["B", "g"]);
    // Without `size` it's still a list box; without `multiple` too, a drop-down, keeping the first; with it
    // again, a list box.
    step(&mut doc, |d| d.set_attr(m, "size", None));
    assert_eq!(picked(&doc, m), ["B", "g"]);
    list_of(&doc, m);
    step(&mut doc, |d| d.set_attr(m, "multiple", None));
    assert_eq!(picked(&doc, m), ["B"]);
    assert!(doc.tree().children(m).any(|c| doc.tag_name(c) == Some("sprig-shown")));
    assert!(!doc.tree().children(m).any(|c| doc.tag_name(c) == Some("sprig-list")));
    step(&mut doc, |d| d.set_attr(m, "multiple", Some("")));
    assert_eq!(picked(&doc, m), ["B"]);
    list_of(&doc, m);
    // `size` changes how tall it is.
    let row = doc.drawn_rect(mirror(&doc, id(&doc, "b"))).unwrap().h;
    step(&mut doc, |d| d.set_attr(m, "size", Some("2")));
    let tall = doc.drawn_rect(list_of(&doc, m)).unwrap().h;
    assert!((tall - (2.0 * row + 2.0)).abs() < 0.5, "{tall} vs {row}");
    // A copy holds one set of boxes.
    let body = doc.body().unwrap();
    let copy = step(&mut doc, |d| d.insert_clone(body, None, m).unwrap());
    let parts = doc
        .tree()
        .children(copy)
        .filter(|&c| doc.tag_name(c).is_some_and(|t| t.starts_with("sprig-")))
        .count();
    assert_eq!(parts, 1);
}

#[test]
fn live_reload_keeps_what_a_list_box_chose() {
    let mut old = Document::from_html("list.html", PAGE);
    step(&mut old, |_| ());
    old.set_option_selected(id(&old, "e"), true);
    old.set_option_selected(id(&old, "a"), false);
    let mut doc = Document::from_html("list.html", PAGE);
    step(&mut doc, |_| ());
    doc.keep_state_from(&old);
    step(&mut doc, |_| ());
    assert_eq!(picked(&doc, id(&doc, "m")), ["D", "E"]);
}
