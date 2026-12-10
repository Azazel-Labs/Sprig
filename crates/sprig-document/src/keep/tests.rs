use crate::{Document, FocusFrom, Input, User, Viewport};

fn viewport() -> Viewport {
    Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: false,
    }
}

const PAGE: &str = "<div id=list style='height: 40px; overflow: auto'><p>a</p><p>b</p><p>c</p><p>d</p><p>e</p></div>\
    <form><input name=who value=Ada><textarea>notes</textarea><input type=checkbox>\
    <input type=range value=20><select><option>red</option><option>green</option></select></form>";

fn by_tag(doc: &Document, tag: &str, nth: usize) -> crate::NodeId {
    let tree = doc.tree();
    tree.descendants(tree.root())
        .filter(|&n| tree.element(n).is_some_and(|e| doc.atoms().name(e.tag) == tag))
        .nth(nth)
        .unwrap()
}

/// A page a user worked on: scrolled, typed into, checked, slid and picked, with the focus in the name field.
fn worked_on() -> Document {
    let mut doc = Document::from_html("page.html", PAGE);
    doc.update(viewport());
    let list = doc.element_by_id("list").unwrap();
    assert!(doc.scroll_to(list, (0.0, 30.0)));
    let area = by_tag(&doc, "textarea", 0);
    doc.focus(User::FIRST, Some(area), FocusFrom::Script);
    doc.input(User::FIRST, Input::Text(" and more"));
    doc.set_checked(by_tag(&doc, "input", 1), true);
    doc.set_value(by_tag(&doc, "input", 2), "70");
    doc.set_value(by_tag(&doc, "select", 0), "green");
    let name = by_tag(&doc, "input", 0);
    doc.focus(User::FIRST, Some(name), FocusFrom::Keyboard);
    doc.input(User::FIRST, Input::Text("!"));
    doc.select(User::FIRST, 1, 3);
    doc.update(viewport());
    doc
}

#[test]
fn a_new_version_keeps_what_users_did() {
    let old = worked_on();
    // The new version adds a heading before everything, and styles the paragraphs.
    let html = format!("<style>p {{ margin: 2px }}</style><h1>Title</h1>{PAGE}");
    let mut doc = Document::from_html("page.html", &html);
    doc.keep_state_from(&old);
    doc.update(viewport());

    let name = by_tag(&doc, "input", 0);
    assert_eq!(doc.value(name), Some("Ada!"));
    assert_eq!(doc.value(by_tag(&doc, "textarea", 0)), Some("notes and more"));
    assert_eq!(doc.checked(by_tag(&doc, "input", 1)), Some(true));
    assert_eq!(doc.value(by_tag(&doc, "input", 2)), Some("70"));
    assert_eq!(doc.value(by_tag(&doc, "select", 0)), Some("green"));
    assert_eq!(doc.focused(User::FIRST), Some(name));
    let s = doc.selection(User::FIRST).unwrap();
    assert_eq!((s.anchor, s.caret), (1, 3));
    let list = doc.element_by_id("list").unwrap();
    assert_eq!(doc.scroll_offset(list), (0.0, 30.0));

    // The frame is the frame of the new version with the same done to it after its first update.
    let kept = doc.current().unwrap().display_list.clone();
    let mut fresh = Document::from_html("page.html", &html);
    fresh.update(viewport());
    let list = fresh.element_by_id("list").unwrap();
    fresh.scroll_to(list, (0.0, 30.0));
    fresh.set_value(by_tag(&fresh, "input", 0), "Ada!");
    fresh.set_value(by_tag(&fresh, "textarea", 0), "notes and more");
    fresh.set_checked(by_tag(&fresh, "input", 1), true);
    fresh.set_value(by_tag(&fresh, "input", 2), "70");
    fresh.set_value(by_tag(&fresh, "select", 0), "green");
    let name = by_tag(&fresh, "input", 0);
    fresh.focus(User::FIRST, Some(name), FocusFrom::Keyboard);
    fresh.select(User::FIRST, 1, 3);
    fresh.update(viewport());
    assert_eq!(kept, fresh.current().unwrap().display_list);
}

#[test]
fn what_the_new_markup_changed_is_the_new_markups() {
    let old = worked_on();
    let html = PAGE
        .replace("value=Ada", "value=Bo")
        .replace(">notes<", ">memo<")
        .replace("type=checkbox", "type=checkbox checked")
        .replace("value=20", "value=40")
        .replace("<option>green</option>", "<option>green</option><option>blue</option>");
    let mut doc = Document::from_html("page.html", &html);
    doc.keep_state_from(&old);
    doc.update(viewport());
    assert_eq!(doc.value(by_tag(&doc, "input", 0)), Some("Bo"));
    assert_eq!(doc.value(by_tag(&doc, "textarea", 0)), Some("memo"));
    assert_eq!(doc.checked(by_tag(&doc, "input", 1)), Some(true));
    assert_eq!(doc.value(by_tag(&doc, "input", 2)), Some("40"));
    assert_eq!(doc.value(by_tag(&doc, "select", 0)), Some("red"));
    // The focus is kept, but the selection isn't over text that's no longer there.
    assert_eq!(doc.focused(User::FIRST), Some(by_tag(&doc, "input", 0)));
}

#[test]
fn elements_with_ids_are_found_wherever_they_moved() {
    let mut old = Document::from_html("page.html", "<div><input id=a></div><input id=b>");
    old.update(viewport());
    let b = old.element_by_id("b").unwrap();
    old.focus(User::FIRST, Some(b), FocusFrom::Script);
    old.input(User::FIRST, Input::Text("typed"));
    let mut doc = Document::from_html("page.html", "<input id=b><section><div><input id=a></div></section>");
    doc.keep_state_from(&old);
    doc.update(viewport());
    let b = doc.element_by_id("b").unwrap();
    assert_eq!(doc.value(b), Some("typed"));
    assert_eq!(doc.value(doc.element_by_id("a").unwrap()), Some(""));
    assert_eq!(doc.focused(User::FIRST), Some(b));
}
