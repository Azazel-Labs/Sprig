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
    let r = doc.drawn_rect(node).unwrap();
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

/// What select `node` shows.
fn shown(doc: &Document, node: NodeId) -> String {
    let shown = doc
        .tree()
        .children(node)
        .find(|&c| doc.tag_name(c) == Some("sprig-shown"))
        .unwrap();
    doc.text_of(shown)
}

/// The `sprig-option`s of select `node`'s picker, by their labels.
fn mirrors(doc: &Document, node: NodeId) -> Vec<NodeId> {
    let picker = doc
        .tree()
        .children(node)
        .find(|&c| doc.tag_name(c) == Some("sprig-picker"))
        .unwrap();
    doc.tree()
        .children(picker)
        .filter(|&c| doc.tag_name(c) == Some("sprig-option"))
        .collect()
}

const PAGE: &str = r#"<html><head><style>
    body { margin: 0 }
    select { width: 120px }
    option:checked { color: red }
</style></head><body>
    <select id="s">
        <option value="a">Apple</option>
        <option id="b" selected>  Banana   split </option>
        <option id="c" value="c" disabled>Cherry</option>
        <optgroup label="More"><option id="d" value="d">Date</option><option id="e" label="Elder" value="e">x</option></optgroup>
    </select>
    <p id="below">Below</p>
    <select id="none"><option disabled>Off</option><option id="on">On</option></select>
    <select id="off" disabled><option>Locked</option></select>
</body></html>"#;

#[test]
fn selects_show_their_chosen_option() {
    let mut doc = Document::from_html("select.html", PAGE);
    step(&mut doc, |_| ());
    let s = id(&doc, "s");
    assert_eq!(shown(&doc, s), "Banana split");
    assert_eq!(
        doc.value(s),
        Some("Banana split"),
        "an option with no value is its text"
    );
    assert_eq!(doc.selected_option(s), Some(id(&doc, "b")));
    assert!(doc.tree().node(id(&doc, "b")).state.contains(ElementState::CHECKED));
    // The first option that isn't disabled, when none is selected.
    let none = id(&doc, "none");
    assert_eq!(doc.selected_option(none), Some(id(&doc, "on")));
    // Options aren't rendered; the select is.
    assert!(doc.element_rect(id(&doc, "b")).is_none());
    assert!(doc.element_rect(s).is_some_and(|r| r.w == 120.0));

    // By value, as a script would.
    assert!(step(&mut doc, |d| d.set_value(s, "d")));
    assert_eq!(shown(&doc, s), "Date");
    assert!(!doc.tree().node(id(&doc, "b")).state.contains(ElementState::CHECKED));
    assert!(!step(&mut doc, |d| d.set_value(s, "nothing")), "no option has it");
    assert_eq!(doc.value(s), Some("d"));
    assert!(step(&mut doc, |d| d.select_option(id(d, "e"))));
    assert_eq!(shown(&doc, s), "Elder", "an option's label is shown");
    // `selected` set on an option chooses it.
    step(&mut doc, |d| d.set_attr(id(d, "b"), "selected", None));
    step(&mut doc, |d| d.set_attr(id(d, "b"), "selected", Some("")));
    assert_eq!(doc.value(s), Some("Banana split"));
}

#[test]
fn options_added_removed_and_relabeled_are_taken_in() {
    let mut doc = Document::from_html("select.html", PAGE);
    step(&mut doc, |_| ());
    let s = id(&doc, "s");
    // Relabeling the chosen one shows it.
    step(&mut doc, |d| d.set_text(id(d, "b"), "Blueberry"));
    assert_eq!(shown(&doc, s), "Blueberry");
    // Removing it chooses the last selected one left, or the first enabled one.
    step(&mut doc, |d| d.remove(id(d, "b")).unwrap());
    assert_eq!(shown(&doc, s), "Apple");
    // An option added is there to choose.
    let added = step(&mut doc, |d| {
        d.create_element(s, None, "option", &[("value", "f")]).unwrap()
    });
    step(&mut doc, |d| d.create_text(added, None, "Fig").unwrap());
    assert!(step(&mut doc, |d| d.set_value(s, "f")));
    assert_eq!(shown(&doc, s), "Fig");
    // A select made from code, and a copy of one, hold one set of boxes.
    let body = doc.body().unwrap();
    let copy = step(&mut doc, |d| d.insert_clone(body, None, s).unwrap());
    let parts = doc
        .tree()
        .children(copy)
        .filter(|&c| doc.tag_name(c).is_some_and(|t| t.starts_with("sprig-")))
        .count();
    assert_eq!(parts, 2);
    assert_eq!(
        shown(&doc, copy),
        "Apple",
        "a copy starts from its options' `selected`, as HTML's does"
    );
}

#[test]
fn a_click_opens_a_picker_and_a_choice_closes_it() {
    let mut doc = Document::from_html("select.html", PAGE);
    step(&mut doc, |_| ());
    let s = id(&doc, "s");
    let at = center(&doc, s);
    assert_eq!(step(&mut doc, |d| click(d, at)), KeyOutcome::Pressed);
    assert_eq!(doc.is_open(s), Some(true));
    assert!(doc.tree().node(s).state.contains(ElementState::OPEN));
    assert_eq!(doc.focused(U), Some(s));
    let list = mirrors(&doc, s);
    assert_eq!(list.len(), 5);
    let labels: Vec<String> = list.iter().map(|&m| doc.text_of(m)).collect();
    assert_eq!(labels, ["Apple", "Banana split", "Cherry", "Date", "Elder"]);
    // Placed under the select, over what's below it.
    let (sr, pr) = (doc.drawn_rect(s).unwrap(), doc.drawn_rect(list[0]).unwrap());
    assert!(
        (pr.y - sr.bottom()).abs() < 4.0 && (pr.x - sr.x).abs() < 2.0,
        "{sr:?} {pr:?}"
    );
    assert_eq!(doc.hit_test(pr.x + 5.0, pr.y + pr.h / 2.0), Some(list[0]));
    // A disabled option isn't chosen.
    assert_eq!(step(&mut doc, |d| click(d, center(d, list[2]))), KeyOutcome::Pressed);
    assert_eq!(doc.is_open(s), Some(true));
    assert_eq!(step(&mut doc, |d| click(d, center(d, list[3]))), KeyOutcome::Edited(s));
    assert_eq!(doc.is_open(s), Some(false));
    assert_eq!(doc.value(s), Some("d"));
    // A press anywhere else closes it without choosing.
    step(&mut doc, |d| click(d, at));
    assert_eq!(doc.is_open(s), Some(true));
    step(&mut doc, |d| click(d, (390.0, 290.0)));
    assert_eq!(doc.is_open(s), Some(false));
    assert_eq!(doc.value(s), Some("d"));
    // A disabled select doesn't open.
    let off = id(&doc, "off");
    step(&mut doc, |d| click(d, center(d, off)));
    assert_eq!(doc.is_open(off), Some(false));
}

#[test]
fn keys_choose_options_and_work_the_picker() {
    let mut doc = Document::from_html("select.html", PAGE);
    step(&mut doc, |_| ());
    let s = id(&doc, "s");
    doc.focus(U, Some(s), FocusFrom::Keyboard);
    // Closed, the arrows choose, skipping disabled options.
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Down, false)),
        KeyOutcome::Edited(s)
    );
    assert_eq!(doc.value(s), Some("d"));
    assert_eq!(step(&mut doc, |d| d.key_down(U, Key::Up, false)), KeyOutcome::Edited(s));
    assert_eq!(doc.value(s), Some("Banana split"));
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::End, false)),
        KeyOutcome::Edited(s)
    );
    assert_eq!(doc.value(s), Some("e"));
    assert_eq!(step(&mut doc, |d| d.key_down(U, Key::End, false)), KeyOutcome::Pressed);
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Home, false)),
        KeyOutcome::Edited(s)
    );
    assert_eq!(doc.value(s), Some("a"));
    // Open, they move the keys' option, and Enter chooses it.
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Space, false)),
        KeyOutcome::Pressed
    );
    assert_eq!(doc.is_open(s), Some(true));
    step(&mut doc, |d| d.key_down(U, Key::Down, false));
    step(&mut doc, |d| d.key_down(U, Key::Down, false));
    assert_eq!(doc.value(s), Some("a"), "not chosen yet");
    let active: Vec<bool> = mirrors(&doc, s)
        .iter()
        .map(|&m| {
            doc.tree()
                .element(m)
                .unwrap()
                .classes
                .iter()
                .any(|&c| doc.atoms.name(c) == "active")
        })
        .collect();
    assert_eq!(active, [false, false, false, true, false]);
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Enter, false)),
        KeyOutcome::Edited(s)
    );
    assert_eq!(doc.is_open(s), Some(false));
    assert_eq!(doc.value(s), Some("d"));
    // Escape closes it without choosing; so does Tab, which goes on to move the focus.
    step(&mut doc, |d| d.key_down(U, Key::Enter, false));
    step(&mut doc, |d| d.key_down(U, Key::Up, false));
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Escape, false)),
        KeyOutcome::Pressed
    );
    assert_eq!((doc.is_open(s), doc.value(s)), (Some(false), Some("d")));
    step(&mut doc, |d| d.key_down(U, Key::Enter, false));
    let to = step(&mut doc, |d| d.key_down(U, Key::Tab, false));
    assert_eq!(doc.is_open(s), Some(false));
    assert_eq!(to, KeyOutcome::Focused(id(&doc, "none")));
}

#[test]
fn an_open_picker_follows_its_options_and_flips_up_without_room() {
    let page = PAGE.replace("<p id=\"below\">Below</p>", "<div style=\"height: 240px\"></div>");
    let mut doc = Document::from_html("select.html", &page);
    step(&mut doc, |_| ());
    let none = id(&doc, "none");
    step(&mut doc, |d| click(d, center(d, none)));
    let list = mirrors(&doc, none);
    assert_eq!(list.len(), 2);
    let (sr, pr) = (doc.drawn_rect(none).unwrap(), doc.drawn_rect(list[1]).unwrap());
    assert!(pr.bottom() <= sr.y + 4.0, "over it: {sr:?} {pr:?}");
    // Options added while it's open are in it.
    let o = step(&mut doc, |d| d.create_element(none, None, "option", &[]).unwrap());
    step(&mut doc, |d| d.create_text(o, None, "More").unwrap());
    assert_eq!(doc.is_open(none), Some(true));
    assert_eq!(mirrors(&doc, none).len(), 3);
}

#[test]
fn an_open_list_is_drawn_outside_its_scroll_containers() {
    let page = r#"<html><body style="margin: 0">
        <div id="box" style="height: 40px; overflow: auto"><select id="s"><option>One</option><option>Two</option>
        <option>Three</option></select><div style="height: 200px"></div></div>
        <p id="below">Below</p></body></html>"#;
    let mut doc = Document::from_html("select.html", page);
    step(&mut doc, |_| ());
    let s = id(&doc, "s");
    step(&mut doc, |d| click(d, center(d, s)));
    let last = *mirrors(&doc, s).last().unwrap();
    let r = doc.drawn_rect(last).unwrap();
    assert!(r.y > 40.0, "past the box's bottom: {r:?}");
    assert_eq!(doc.hit_test(r.x + 5.0, r.y + r.h / 2.0), Some(last));
    // It follows the select as the box scrolls.
    let before = doc.drawn_rect(last).unwrap().y;
    step(&mut doc, |d| d.scroll_to(id(d, "box"), (0.0, 10.0)));
    let after = doc.drawn_rect(last).unwrap().y;
    assert!((before - after - 10.0).abs() < 0.5, "{before} {after}");
}
