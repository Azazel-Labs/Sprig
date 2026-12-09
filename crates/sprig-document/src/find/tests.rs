use super::*;
use crate::{FocusFrom, Viewport};

const P1: User = User::FIRST;

fn viewport() -> Viewport {
    Viewport {
        width: 400.0,
        height: 120.0,
        auto_height: false,
    }
}

const PAGE: &str = r#"<html><head><style>
    body { margin: 0; font-size: 14px }
    p { margin: 0 0 10px 0 }
    .list { height: 40px; overflow-y: scroll }
    .list p { height: 30px; margin: 0 }
</style></head><body>
    <input id="name" value="cat, Cat and CAT">
    <input id="secret" type="password" value="cat">
    <p id="one">A sprig of thyme</p>
    <div>Sprig, not selectable</div>
    <div class="list" id="list"><p id="r1">Row one</p><p id="r2">Row two</p><p id="r3">Row with a Sprig</p></div>
</body></html>"#;

fn page() -> Document {
    let mut doc = Document::from_html("find.html", PAGE);
    doc.update(viewport());
    doc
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

fn editing(doc: &mut Document, id: &str) -> NodeId {
    let field = doc.element_by_id(id).unwrap();
    doc.focus(P1, Some(field), FocusFrom::Script);
    doc.update(viewport());
    field
}

fn selected(doc: &Document) -> Range<usize> {
    doc.selection(P1).unwrap().range()
}

#[test]
fn occurrences_match_whole_characters_in_either_case() {
    let all = |hay, needle, case| occurrences(hay, needle, case).collect::<Vec<_>>();
    assert_eq!(all("cat, Cat and CAT", "cat", false), [0..3, 5..8, 13..16]);
    assert_eq!(all("cat, Cat and CAT", "cat", true), vec![(0..3)]);
    assert_eq!(all("aaaa", "aa", true), [0..2, 2..4], "not overlapping");
    assert_eq!(all("Straße STRASSE", "straße", false), vec![(0..7)]);
    assert_eq!(all("ÉCOLE école", "école", false), [0..6, 7..13]);
    assert!(all("cat", "", false).is_empty());
}

#[test]
fn find_selects_the_next_match_in_a_field_and_goes_round() {
    let mut doc = page();
    let name = editing(&mut doc, "name");
    let opts = FindOptions::default();
    // The caret starts at the end: the first match is round from the start.
    assert_eq!(step(&mut doc, |d| d.find(P1, "cat", opts)), Some(name));
    assert_eq!(selected(&doc), 0..3);
    assert_eq!(step(&mut doc, |d| d.find(P1, "cat", opts)), Some(name));
    assert_eq!(selected(&doc), 5..8);
    let back = FindOptions {
        backwards: true,
        ..opts
    };
    assert_eq!(step(&mut doc, |d| d.find(P1, "cat", back)), Some(name));
    assert_eq!(selected(&doc), 0..3);
    assert_eq!(step(&mut doc, |d| d.find(P1, "cat", back)), Some(name));
    assert_eq!(selected(&doc), 13..16, "round to the last");
    let case = FindOptions {
        match_case: true,
        ..opts
    };
    assert_eq!(doc.find(P1, "CAT", case), Some(name));
    assert_eq!(selected(&doc), 13..16);
    assert_eq!(doc.find(P1, "dog", opts), None);
    assert_eq!(selected(&doc), 13..16, "nothing found leaves it");
}

#[test]
fn replace_next_replaces_a_selected_match_then_finds_the_next() {
    let mut doc = page();
    let name = editing(&mut doc, "name");
    let opts = FindOptions::default();
    // Nothing selected matches: it only finds.
    assert_eq!(
        step(&mut doc, |d| d.replace_next(P1, "cat", "dog", opts)),
        KeyOutcome::Caret(name)
    );
    assert_eq!(selected(&doc), 0..3);
    assert_eq!(
        step(&mut doc, |d| d.replace_next(P1, "cat", "dog", opts)),
        KeyOutcome::Edited(name)
    );
    assert_eq!(doc.value(name), Some("dog, Cat and CAT"));
    assert_eq!(selected(&doc), 5..8, "the next is selected");
    assert_eq!(step(&mut doc, |d| d.replace_all(P1, "cat", "cow", opts)), 2);
    assert_eq!(doc.value(name), Some("dog, cow and cow"));
    assert_eq!(doc.replace_all(P1, "cat", "cow", opts), 0);
    assert_eq!(doc.replace_next(P1, "cat", "cow", opts), KeyOutcome::Ignored);
    // Backwards, what replaced one isn't found again.
    doc.set_value(name, "aa aa");
    assert!(doc.select(P1, 3, 5));
    let back = FindOptions {
        backwards: true,
        ..opts
    };
    assert_eq!(doc.replace_next(P1, "aa", "aaaa", back), KeyOutcome::Edited(name));
    assert_eq!(doc.value(name), Some("aa aaaa"));
    assert_eq!(selected(&doc), 0..2);
}

#[test]
fn delete_takes_out_the_selection() {
    let mut doc = page();
    let name = editing(&mut doc, "name");
    assert_eq!(doc.delete(P1), KeyOutcome::Caret(name), "nothing selected");
    doc.select(P1, 3, 8);
    assert_eq!(step(&mut doc, |d| d.delete(P1)), KeyOutcome::Edited(name));
    assert_eq!(doc.value(name), Some("cat and CAT"));
    assert_eq!(selected(&doc), 3..3);
    doc.focus(P1, None, FocusFrom::Script);
    assert_eq!(doc.delete(P1), KeyOutcome::Ignored, "not in a field");
}

#[test]
fn a_password_is_not_searched() {
    let mut doc = page();
    editing(&mut doc, "secret");
    let opts = FindOptions::default();
    assert_eq!(doc.find(P1, "cat", opts), None);
    assert_eq!(doc.replace_all(P1, "cat", "dog", opts), 0);
}

#[test]
fn find_on_the_page_selects_selectable_text_and_scrolls_to_it() {
    let mut doc = page();
    let opts = FindOptions::default();
    let one = doc.element_by_id("one").unwrap();
    let r3 = doc.element_by_id("r3").unwrap();
    let list = doc.element_by_id("list").unwrap();
    assert_eq!(step(&mut doc, |d| d.find(P1, "sprig", opts)), Some(one));
    assert_eq!(doc.page_selection(P1).as_deref(), Some("sprig"));
    // The unselectable one is passed over; the row is scrolled to.
    assert_eq!(step(&mut doc, |d| d.find(P1, "sprig", opts)), Some(r3));
    assert_eq!(doc.page_selection(P1).as_deref(), Some("Sprig"));
    assert!(doc.scroll_offset(list).1 > 0.0, "the list scrolled to show it");
    assert_eq!(step(&mut doc, |d| d.find(P1, "sprig", opts)), Some(one), "round again");
    let back = FindOptions {
        backwards: true,
        ..opts
    };
    assert_eq!(step(&mut doc, |d| d.find(P1, "sprig", back)), Some(r3));
    assert_eq!(doc.find(P1, "thyme sprig", opts), None);
    assert_eq!(doc.delete(P1), KeyOutcome::Ignored, "page text can't be deleted");
}
