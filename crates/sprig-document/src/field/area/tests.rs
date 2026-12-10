use super::*;
use crate::Viewport;
use crate::focus::{FocusFrom, Key, User};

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

fn caret(doc: &Document) -> usize {
    doc.selection(U).unwrap().caret
}

fn has_class(doc: &Document, node: NodeId, class: &str) -> bool {
    doc.tree()
        .element(node)
        .unwrap()
        .has_class(doc.atoms().get(class).unwrap())
}

/// The text of `node`'s text nodes.
fn text(doc: &Document, node: NodeId) -> String {
    doc.tree()
        .descendants(node)
        .filter_map(|n| match &doc.tree().node(n).kind {
            NodeKind::Text(t) => Some(t.to_string()),
            _ => None,
        })
        .collect()
}

/// The part of text area `node` made in it of that `tag`.
fn part(doc: &Document, node: NodeId, tag: &str) -> NodeId {
    doc.tree()
        .descendants(node)
        .find(|&c| doc.tag_name(c) == Some(tag))
        .unwrap()
}

const PAGE: &str = "<html><head><style>
    body { margin: 0 }
    textarea { width: 200px; height: 60px; padding: 0; border: 0; font-size: 10px; line-height: 20px }
</style></head><body>
    <textarea id=\"t\">
one &amp; two
<b>three</b></textarea>
    <textarea id=\"empty\" placeholder=\"Say something\"></textarea>
    <p id=\"after\">After</p>
</body></html>";

#[test]
fn text_areas_start_from_their_text() {
    let mut doc = Document::from_html("area.html", PAGE);
    step(&mut doc, |_| ());
    let t = id(&doc, "t");
    assert!(doc.is_text_field(t));
    // The line break after the start tag is left out, references are read, tags are text.
    assert_eq!(doc.value(t), Some("one & two\n<b>three</b>"));
    let empty = id(&doc, "empty");
    assert_eq!(doc.value(empty), Some(""));
    assert!(
        doc.tree()
            .node(empty)
            .state
            .contains(sprig_dom::ElementState::PLACEHOLDER_SHOWN)
    );
    assert_eq!(text(&doc, part(&doc, empty, "sprig-text")), "Say something");
    // The value shown is the text box's; the starting text is hidden.
    assert!(doc.element_rect(part(&doc, t, "sprig-default")).is_none());
    let rect = doc.element_rect(part(&doc, t, "sprig-text")).unwrap();
    assert_eq!(rect.h, 40.0, "two lines");

    // A script's value keeps its line breaks; a copy starts from the starting text.
    assert!(step(&mut doc, |d| d.set_value(t, "a\r\nb\rc\td\u{7}")));
    assert_eq!(doc.value(t), Some("a\nb\nc\td"));
    let copy = step(&mut doc, |d| d.insert_clone(d.tree().root(), None, t).unwrap());
    assert_eq!(doc.value(copy), Some("one & two\n<b>three</b>"));

    // Text put into an area nobody has edited is its starting text, and its value.
    step(&mut doc, |d| {
        let text = d.create_text(empty, None, "Hello\nthere").unwrap();
        let _ = text;
    });
    assert_eq!(doc.value(empty), Some("Hello\nthere"));
    assert!(doc.element_rect(part(&doc, empty, "sprig-default")).is_none());
    assert_eq!(text(&doc, part(&doc, empty, "sprig-text")), "Hello\nthere");
}

#[test]
fn enter_types_a_line_break_and_the_arrows_move_through_lines() {
    let mut doc = Document::from_html("area.html", PAGE);
    step(&mut doc, |_| ());
    let t = id(&doc, "t");
    step(&mut doc, |d| d.set_value(t, "abc\ndefgh\n"));
    step(&mut doc, |d| d.focus(U, Some(t), FocusFrom::Keyboard));
    assert_eq!(caret(&doc), 10, "at the end, on the empty last line");
    assert_eq!(step(&mut doc, |d| d.key_down(U, Key::Up, false)), KeyOutcome::Caret(t));
    assert_eq!(caret(&doc), 4, "the start of the line above");
    step(&mut doc, |d| d.key_down(U, Key::End, false));
    assert_eq!(caret(&doc), 9, "the line's end, before its break");
    step(&mut doc, |d| d.key_down(U, Key::Up, false));
    assert_eq!(caret(&doc), 3, "as near as the shorter line has");
    step(&mut doc, |d| d.key_down(U, Key::Home, false));
    assert_eq!(caret(&doc), 0);
    // From the first line up: nowhere further, so the focus moves on.
    assert_ne!(step(&mut doc, |d| d.key_down(U, Key::Up, false)), KeyOutcome::Caret(t));

    step(&mut doc, |d| d.focus(U, Some(t), FocusFrom::Keyboard));
    step(&mut doc, |d| d.select(U, 1, 1));
    assert_eq!(
        step(&mut doc, |d| d.key_down(U, Key::Enter, false)),
        KeyOutcome::Edited(t)
    );
    assert_eq!(doc.value(t), Some("a\nbc\ndefgh\n"));
    assert_eq!(caret(&doc), 2);
    step(&mut doc, |d| d.insert_text(U, "x\r\ny"));
    assert_eq!(doc.value(t), Some("a\nx\nybc\ndefgh\n"), "a paste keeps its lines");
    // Down on the first line goes to the second, as near its x.
    step(&mut doc, |d| d.select(U, 1, 1));
    step(&mut doc, |d| d.key_down(U, Key::Down, false));
    assert_eq!(caret(&doc), 3);
    // Shift extends over lines; the selection is drawn as boxes on each.
    step(&mut doc, |d| d.select(U, 1, 1));
    step(&mut doc, |d| d.key_down(U, Key::Down, true));
    step(&mut doc, |d| d.key_down(U, Key::Down, true));
    step(&mut doc, |d| d.key_down(U, Key::End, true));
    let s = doc.selection(U).unwrap();
    assert_eq!((s.anchor, s.caret), (1, 7));
    let on: Vec<NodeId> = doc
        .tree()
        .descendants(t)
        .filter(|&n| doc.tag_name(n) == Some("sprig-selection") && has_class(&doc, n, "on"))
        .collect();
    assert_eq!(
        on.len(),
        3,
        "the first line's end, the line between, the last line's start"
    );
}

#[test]
fn the_caret_is_kept_in_view_and_clicks_land_on_lines() {
    let mut doc = Document::from_html("area.html", PAGE);
    step(&mut doc, |_| ());
    let t = id(&doc, "t");
    let lines: Vec<String> = (0..10).map(|i| format!("line {i}")).collect();
    step(&mut doc, |d| d.set_value(t, &lines.join("\n")));
    step(&mut doc, |d| d.focus(U, Some(t), FocusFrom::Keyboard));
    // Three lines show; the caret at the end scrolls the last into view.
    assert_eq!(doc.scroll_offset(t), (0.0, 140.0));
    let c = part(&doc, t, "sprig-caret");
    assert_eq!(doc.drawn_rect(c).map(|r| (r.y, r.h)), Some((40.0, 20.0)));
    step(&mut doc, |d| d.key_down(U, Key::SelectAll, false));
    step(&mut doc, |d| d.select(U, 0, 0));
    assert_eq!(doc.scroll_offset(t), (0.0, 0.0), "back to the top for a caret there");
    // A scroll by the wheel stays: only a caret that moves brings it back.
    step(&mut doc, |d| d.scroll_to(t, (0.0, 60.0)));
    step(&mut doc, |_| ());
    assert_eq!(doc.scroll_offset(t), (0.0, 60.0));
    // A click on the second line shown (line 4, scrolled) puts the caret on it.
    let r = doc.element_rect(t).unwrap();
    step(&mut doc, |d| d.pointer_in_field(U, t, r.x + 0.2, r.y + 30.0));
    let line4 = lines[..4].iter().map(|l| l.len() + 1).sum::<usize>();
    assert_eq!(caret(&doc), line4);
}
