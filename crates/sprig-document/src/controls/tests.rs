use sprig_dom::ElementState;

use super::*;
use crate::Viewport;
use crate::focus::{FocusFrom, User};
use crate::input::{Button, Input, Pointer};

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

fn center(doc: &Document, node: NodeId) -> (f32, f32) {
    let r = doc.element_rect(node).unwrap();
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn click(doc: &mut Document, (x, y): (f32, f32)) -> KeyOutcome {
    let p = Pointer::mouse(x, y);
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

fn checked(doc: &Document, name: &str) -> bool {
    let n = id(doc, name);
    let state = doc.tree().node(n).state.contains(ElementState::CHECKED);
    assert_eq!(doc.checked(n), Some(state), "{name}: :checked follows checked()");
    state
}

const CHECKS: &str = r#"<html><head><style>
    body { margin: 0 }
    input:checked { margin-left: 20px }
</style></head><body>
    <input id="c" type="checkbox" checked><input id="d" type="checkbox" value="yes">
    <label id="l"><input id="e" type="checkbox"><span>Sound</span></label>
    <label id="lf" for="d">Music</label>
    <form><input id="r1" type="radio" name="g" checked><input id="r2" type="radio" name="g" checked>
        <input id="r3" type="radio" name="g" disabled></form>
    <input id="s1" type="radio" name="g" checked><input id="s2" type="radio" name="g">
    <input id="x" type="checkbox" disabled checked>
</body></html>"#;

#[test]
fn checkboxes_and_radio_buttons_check_and_uncheck() {
    let mut doc = Document::from_html("checks.html", CHECKS);
    step(&mut doc, |_| ());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    assert!(checked(&doc, "c") && !checked(&doc, "d"));
    assert_eq!(doc.value(id(&doc, "c")), Some("on"));
    assert_eq!(doc.value(id(&doc, "d")), Some("yes"));
    assert!(!doc.is_text_field(id(&doc, "c")));
    // The last radio button checked in markup wins its group; a group is its form's.
    assert!(!checked(&doc, "r1") && checked(&doc, "r2") && checked(&doc, "s1"));
    // `:checked` styles.
    let left = |doc: &Document, name: &str| doc.element_rect(id(doc, name)).unwrap().x;
    assert_eq!(left(&doc, "c"), 20.0);

    // A click toggles a checkbox, and on a label the control it holds or names.
    let c = id(&doc, "c");
    assert_eq!(step(&mut doc, |d| click(d, center(d, c))), KeyOutcome::Edited(c));
    assert!(!checked(&doc, "c"));
    let (e, span) = (id(&doc, "e"), doc.tree().children(id(&doc, "l")).nth(1).unwrap());
    assert_eq!(step(&mut doc, |d| click(d, center(d, span))), KeyOutcome::Edited(e));
    assert!(checked(&doc, "e"));
    let d = id(&doc, "d");
    assert_eq!(
        step(&mut doc, |doc| click(doc, center(doc, id(doc, "lf")))),
        KeyOutcome::Edited(d)
    );
    assert!(checked(&doc, "d"));
    // A disabled one doesn't change.
    let x = id(&doc, "x");
    step(&mut doc, |d| click(d, center(d, x)));
    assert!(checked(&doc, "x"));

    // Checking a radio button unchecks the rest of its group, and only its group.
    let r1 = id(&doc, "r1");
    assert_eq!(step(&mut doc, |d| click(d, center(d, r1))), KeyOutcome::Edited(r1));
    assert!(checked(&doc, "r1") && !checked(&doc, "r2") && checked(&doc, "s1"));
    // Clicking a checked one again leaves it checked.
    assert_eq!(step(&mut doc, |d| click(d, center(d, r1))), KeyOutcome::Pressed);
    assert!(checked(&doc, "r1"));

    // Space presses and toggles on its way up, as for a button.
    step(&mut doc, |d| d.focus(U, Some(c), FocusFrom::Keyboard));
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Space, false)),
        KeyOutcome::Pressed
    );
    assert!(!checked(&doc, "c"));
    assert_eq!(step(&mut doc, |d| d.key_up(U, Key::Space)), KeyOutcome::Edited(c));
    assert!(checked(&doc, "c"));

    // The arrow keys move the check through a group, skipping a disabled one, and the focus with it.
    let r2 = id(&doc, "r2");
    step(&mut doc, |d| d.focus(U, Some(r1), FocusFrom::Keyboard));
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Right, false)),
        KeyOutcome::Edited(r2)
    );
    assert!(checked(&doc, "r2") && !checked(&doc, "r1"));
    assert_eq!(doc.focused(U), Some(r2));
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Right, false)),
        KeyOutcome::Edited(r1)
    );
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Up, false)),
        KeyOutcome::Edited(r2)
    );

    // From code and from the attribute.
    assert!(step(&mut doc, |d| d.set_checked(id(d, "s2"), true)));
    assert!(!checked(&doc, "s1") && checked(&doc, "s2") && checked(&doc, "r2"));
    assert!(!doc.set_checked(id(&doc, "s2"), true));
    // An attribute set again to what it was changes nothing, so it's taken away first.
    step(&mut doc, |d| d.set_attr(id(d, "s1"), "checked", None));
    assert!(checked(&doc, "s2"));
    step(&mut doc, |d| d.set_attr(id(d, "s1"), "checked", Some("")));
    assert!(checked(&doc, "s1") && !checked(&doc, "s2"));
    step(&mut doc, |d| d.set_attr(c, "checked", None));
    assert!(!checked(&doc, "c"));
    step(&mut doc, |d| d.set_attr(d.element_by_id("d").unwrap(), "value", None));
    assert_eq!(doc.value(d), Some("on"));
}

const SLIDERS: &str = r#"<html><head><style>
    body { margin: 0 }
    input { margin: 0 }
    #a { width: 214px }
</style></head><body>
    <input id="a" type="range">
    <input id="b" type="range" min="-1" max="1" step="0.1" value="0.25">
    <input id="c" type="range" min="10" max="5" step="any">
    <input id="d" type="range" max="7" step="3" value="7">
</body></html>"#;

/// A slider's fill width, from its style.
fn fill(doc: &Document, node: NodeId) -> String {
    let c = &doc.controls.list[doc.control_index(node).unwrap()];
    doc.attr(c.fill.unwrap(), "style").unwrap().to_owned()
}

#[test]
fn sliders_keep_their_values_in_bounds_and_on_steps() {
    let mut doc = Document::from_html("sliders.html", SLIDERS);
    step(&mut doc, |_| ());
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|n| id(&doc, n));
    assert_eq!(doc.range(a), Some((0.0, 100.0, 1.0, 50.0)));
    assert_eq!(doc.value(a), Some("50"));
    assert_eq!(fill(&doc, a), "width: 50%");
    // 0.25 is between steps of 0.1 from -1: the nearest is 0.3, written as such.
    assert_eq!(doc.value(b), Some("0.3"));
    // A max below min is min; `any` takes every value.
    assert_eq!(doc.range(c), Some((10.0, 10.0, 0.0, 10.0)));
    assert_eq!(fill(&doc, c), "width: 0%");
    // 7 isn't a step from 0 by 3: the last step before max, 6.
    assert_eq!(doc.value(d), Some("6"));

    assert!(step(&mut doc, |doc| doc.set_value(a, "73.6")));
    assert_eq!(doc.value(a), Some("74"));
    assert!(step(&mut doc, |doc| doc.set_value(a, "500")));
    assert_eq!(doc.value(a), Some("100"));
    assert_eq!(fill(&doc, a), "width: 100%");
    assert!(step(&mut doc, |doc| doc.set_value(a, "lots")));
    assert_eq!(doc.value(a), Some("50"));
    assert!(!doc.set_value(a, "50"));
    step(&mut doc, |doc| doc.set_attr(b, "min", Some("0.5")));
    assert_eq!(doc.value(b), Some("0.5"));
    step(&mut doc, |doc| doc.set_attr(b, "value", Some("0.84")));
    assert_eq!(doc.value(b), Some("0.8"));

    // Keys.
    step(&mut doc, |doc| doc.focus(U, Some(a), FocusFrom::Keyboard));
    let press = |doc: &mut Document, key| step(doc, |doc| doc.key_down(U, key, false));
    assert_eq!(press(&mut doc, Key::Right), KeyOutcome::Edited(a));
    assert_eq!(doc.value(a), Some("51"));
    press(&mut doc, Key::Down);
    press(&mut doc, Key::Down);
    assert_eq!(doc.value(a), Some("49"));
    press(&mut doc, Key::PageUp);
    assert_eq!(doc.value(a), Some("59"));
    press(&mut doc, Key::End);
    assert_eq!(doc.value(a), Some("100"));
    assert_eq!(
        press(&mut doc, Key::Up),
        KeyOutcome::Pressed,
        "at the end, taken but not changed"
    );
    press(&mut doc, Key::Home);
    assert_eq!(doc.value(a), Some("0"));

    // The pointer: a press jumps to it, a drag follows it, past the ends too. The track is the slider's width
    // less 7 px each side for the thumb: 200 px.
    let r = doc.element_rect(a).unwrap();
    let y = r.y + r.h / 2.0;
    let p = |x: f32| Pointer::mouse(r.x + x, y);
    doc.input(U, Input::PointerMove(p(57.0)));
    let down = doc.input(
        U,
        Input::PointerDown {
            pointer: p(57.0),
            button: Button::Primary,
        },
    );
    assert_eq!(down.outcome, KeyOutcome::Edited(a));
    assert!(down.taken);
    step(&mut doc, |_| ());
    assert_eq!(doc.value(a), Some("25"));
    assert_eq!(doc.focused(U), Some(a));
    let moved = doc.input(U, Input::PointerMove(p(500.0)));
    assert_eq!(moved.outcome, KeyOutcome::Edited(a));
    step(&mut doc, |_| ());
    assert_eq!(doc.value(a), Some("100"));
    doc.input(
        U,
        Input::PointerUp {
            pointer: p(500.0),
            button: Button::Primary,
        },
    );
    step(&mut doc, |_| ());
    assert_eq!(doc.value(a), Some("100"), "letting go changes nothing");
}

#[test]
fn an_input_whose_type_changes_is_made_again() {
    let mut doc = Document::from_html("kinds.html", r#"<input id="i" value="7">"#);
    step(&mut doc, |_| ());
    let i = id(&doc, "i");
    assert!(doc.is_text_field(i));
    assert_eq!(doc.value(i), Some("7"));
    step(&mut doc, |d| d.set_attr(i, "type", Some("checkbox")));
    assert!(!doc.is_text_field(i));
    assert_eq!((doc.checked(i), doc.value(i)), (Some(false), Some("7")));
    step(&mut doc, |d| d.set_attr(i, "type", Some("range")));
    assert_eq!(doc.value(i), Some("7"));
    assert_eq!(doc.checked(i), None);
    assert_eq!(doc.tree().children(i).count(), 1, "the check is gone");
    step(&mut doc, |d| d.set_attr(i, "type", Some("RANGE")));
    step(&mut doc, |d| d.set_attr(i, "type", Some("text")));
    assert!(doc.is_text_field(i));
    assert_eq!(doc.value(i), Some("7"));
    assert_eq!(doc.range(i), None);
    // Removed: let go of.
    step(&mut doc, |d| d.set_attr(i, "type", Some("radio")));
    step(&mut doc, |d| d.remove(i).unwrap());
    assert!(doc.controls.list.is_empty());
}

#[test]
fn copies_of_inputs_hold_one_set_of_boxes() {
    let mut doc = Document::from_html(
        "copies.html",
        r#"<div id="p"><input id="t" value="a"><input id="k" type="checkbox" checked></div>"#,
    );
    step(&mut doc, |_| ());
    let p = id(&doc, "p");
    for name in ["t", "k"] {
        let copy = step(&mut doc, |d| d.insert_clone(p, None, id(d, name)).unwrap());
        assert_eq!(doc.tree().children(copy).count(), 1, "{name}");
    }
    let copy = doc.tree().children(p).last().unwrap();
    assert_eq!(doc.checked(copy), Some(true));
}
