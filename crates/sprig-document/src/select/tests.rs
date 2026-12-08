use crate::input::{Button, Input, KeyEvent, Modifiers, Pointer};
use crate::{Document, KeyOutcome, NodeId, User, Viewport};
use sprig_layout::Rect;
use sprig_style::computed::UserSelect;

const P1: User = User::FIRST;

fn viewport() -> Viewport {
    Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: false,
    }
}

const PAGE: &str = r#"<html><head><style>
    body { margin: 0; font-size: 14px }
    p { margin: 0 0 10px 0 }
    .narrow { width: 120px }
    .list { height: 40px; overflow-y: scroll }
    .list p { height: 30px; margin: 0 }
    .free { user-select: text }
</style></head><body>
    <p id="one">Hello there world</p>
    <p id="two">Second <a id="link" href="next.html">line</a> here</p>
    <div id="plain">Not selectable</div>
    <div class="free" id="free">Chosen text</div>
    <button id="b">Press</button>
    <div class="list" id="list"><p id="r1">Row one</p><p id="r2">Row two</p><p id="r3">Row three</p></div>
</body></html>"#;

fn page() -> Document {
    let mut doc = Document::from_html("select.html", PAGE);
    doc.update(viewport());
    doc
}

fn id(doc: &Document, id: &str) -> NodeId {
    doc.element_by_id(id).unwrap()
}

fn rect(doc: &Document, name: &str) -> Rect {
    doc.element_rect(id(doc, name)).unwrap()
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

fn mouse(x: f32, y: f32, time: f64) -> Pointer {
    Pointer::mouse(x, y).at_time(time)
}

fn down(doc: &mut Document, (x, y): (f32, f32), time: f64) -> KeyOutcome {
    doc.input(P1, Input::PointerMove(mouse(x, y, time)));
    let pointer = mouse(x, y, time);
    doc.input(
        P1,
        Input::PointerDown {
            pointer,
            button: Button::Primary,
        },
    )
    .outcome
}

fn up(doc: &mut Document, (x, y): (f32, f32), time: f64) -> KeyOutcome {
    let pointer = mouse(x, y, time);
    doc.input(
        P1,
        Input::PointerUp {
            pointer,
            button: Button::Primary,
        },
    )
    .outcome
}

/// A drag from one point to another, the frame brought up to date (and checked) at each step.
fn drag(doc: &mut Document, from: (f32, f32), to: (f32, f32)) -> KeyOutcome {
    step(doc, |doc| down(doc, from, 0.0));
    for k in 1..=4 {
        let f = k as f32 / 4.0;
        let at = (from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
        step(doc, |doc| {
            doc.input(P1, Input::PointerMove(mouse(at.0, at.1, 0.1 * k as f64)))
        });
    }
    step(doc, |doc| up(doc, to, 0.5))
}

fn click(doc: &mut Document, at: (f32, f32), time: f64) -> KeyOutcome {
    down(doc, at, time);
    up(doc, at, time)
}

fn ctrl(key: &'static str, code: &'static str) -> Input<'static> {
    Input::Key(KeyEvent::down(key, code).with_mods(Modifiers::new(false, true, false, false)))
}

/// Where a line of an element's text starts and ends, a little in.
fn start(doc: &Document, name: &str) -> (f32, f32) {
    let r = rect(doc, name);
    (r.x + 1.0, r.y + r.h / 2.0)
}

fn style(doc: &Document, name: &str) -> UserSelect {
    doc.current().unwrap().styles.get(id(doc, name)).unwrap().user_select
}

#[test]
fn the_page_is_unselectable_but_its_text_blocks() {
    let doc = page();
    assert_eq!(style(&doc, "one"), UserSelect::Text);
    assert_eq!(style(&doc, "link"), UserSelect::Text, "inherited from its paragraph");
    assert_eq!(style(&doc, "plain"), UserSelect::None);
    assert_eq!(style(&doc, "free"), UserSelect::Text);
    assert_eq!(style(&doc, "b"), UserSelect::None);
    let mut doc = Document::from_html(
        "u.html",
        "<html><head><style>p { user-select: none } span { user-select: auto } div { user-select: text }</style></head>\
         <body><p id='p'><span id='s'>x</span></p><div id='d'>y</div></body></html>",
    );
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    assert_eq!(style(&doc, "p"), UserSelect::None);
    assert_eq!(style(&doc, "s"), UserSelect::None);
    assert_eq!(style(&doc, "d"), UserSelect::Text);
}

/// A clipboard the test reads.
struct Board(std::sync::Arc<std::sync::Mutex<String>>);

impl crate::Clipboard for Board {
    fn get_text(&mut self) -> Option<String> {
        Some(self.0.lock().unwrap().clone())
    }

    fn set_text(&mut self, text: &str) {
        *self.0.lock().unwrap() = text.to_string();
    }
}

#[test]
fn dragging_selects_across_paragraphs_and_copies() {
    let mut doc = page();
    let one = rect(&doc, "one");
    let two = rect(&doc, "two");
    // From inside "Hello" to the end of the second paragraph, past its text.
    let from = (one.x + 1.0, one.y + one.h / 2.0);
    let out = drag(&mut doc, from, (two.x + 390.0, two.y + two.h / 2.0));
    assert_eq!(out, KeyOutcome::Ignored);
    assert_eq!(
        doc.page_selection(P1).as_deref(),
        Some("Hello there world\nSecond line here")
    );
    assert!(!doc.media.highlights.is_empty());
    let out = doc.input(P1, ctrl("c", "KeyC")).outcome;
    assert_eq!(out, KeyOutcome::Copied(id(&doc, "one")));
    assert_eq!(doc.copied(), "Hello there world\nSecond line here");
    // With a clipboard plugged in, it goes there too; it can't be cut, so cutting copies it.
    let board = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    doc.set_clipboard(Some(Box::new(Board(board.clone()))));
    assert_eq!(doc.cut(P1), KeyOutcome::Copied(id(&doc, "one")));
    assert_eq!(*board.lock().unwrap(), "Hello there world\nSecond line here");
    // Dragging back up takes the second paragraph out again.
    step(&mut doc, |doc| {
        let pointer = mouse(from.0, from.1, 1.0);
        doc.input(
            P1,
            Input::PointerDown {
                pointer,
                button: Button::Primary,
            },
        );
        doc.input(P1, Input::PointerMove(mouse(one.x + 390.0, one.y + 2.0, 1.1)));
        up(doc, (one.x + 390.0, one.y + 2.0), 1.2);
    });
    assert_eq!(doc.page_selection(P1).as_deref(), Some("Hello there world"));
    // A click elsewhere takes it away.
    step(&mut doc, |doc| click(doc, (two.x + 300.0, two.y + two.h / 2.0), 3.0));
    assert_eq!(doc.page_selection(P1), None);
    assert!(doc.media.highlights.is_empty());
}

#[test]
fn clicks_select_words_and_paragraphs() {
    let mut doc = page();
    let one = rect(&doc, "one");
    // Somewhere in "there".
    let at = (one.x + 50.0, one.y + one.h / 2.0);
    step(&mut doc, |doc| {
        click(doc, at, 0.0);
        click(doc, at, 0.1)
    });
    assert_eq!(doc.page_selection(P1).as_deref(), Some("there"));
    step(&mut doc, |doc| click(doc, at, 0.2));
    assert_eq!(doc.page_selection(P1).as_deref(), Some("Hello there world"));
    // A single click selects nothing.
    step(&mut doc, |doc| click(doc, at, 2.0));
    assert_eq!(doc.page_selection(P1), None);
}

#[test]
fn unselectable_text_isnt_selected() {
    let mut doc = page();
    let plain = rect(&doc, "plain");
    drag(
        &mut doc,
        (plain.x + 1.0, plain.y + 5.0),
        (plain.x + 80.0, plain.y + 5.0),
    );
    assert_eq!(doc.page_selection(P1), None);
    // An element made selectable is.
    let free = rect(&doc, "free");
    drag(&mut doc, (free.x + 1.0, free.y + 5.0), (free.x + 300.0, free.y + 5.0));
    assert_eq!(doc.page_selection(P1).as_deref(), Some("Chosen text"));
    // Ctrl+A selects all there is to select, but no button's label, nor the plain text.
    assert_eq!(doc.input(P1, ctrl("a", "KeyA")).outcome, KeyOutcome::Pressed);
    let all = doc.page_selection(P1).unwrap();
    assert!(
        all.starts_with("Hello there world\nSecond line here\nChosen text\nRow one"),
        "{all}"
    );
    assert!(!all.contains("Press") && !all.contains("Not selectable"), "{all}");
    step(&mut doc, |_| {});
}

#[test]
fn a_drag_over_a_link_doesnt_follow_it() {
    let mut doc = page();
    let link = rect(&doc, "link");
    let out = drag(
        &mut doc,
        (link.x + 2.0, link.y + link.h / 2.0),
        (link.x + link.w - 1.0, link.y + link.h / 2.0),
    );
    assert_eq!(out, KeyOutcome::Ignored);
    assert!(doc.page_selection(P1).is_some());
    // A click on it does.
    let at = (link.x + 2.0, link.y + link.h / 2.0);
    assert_eq!(click(&mut doc, at, 5.0), KeyOutcome::Activated(id(&doc, "link")));
    assert_eq!(doc.page_selection(P1), None);
}

#[test]
fn the_cursor_shows_selectable_text() {
    let mut doc = page();
    let at = start(&doc, "one");
    doc.input(P1, Input::PointerMove(mouse(at.0, at.1, 0.0)));
    assert_eq!(doc.cursor(P1), "text");
    let plain = start(&doc, "plain");
    doc.input(P1, Input::PointerMove(mouse(plain.0, plain.1, 0.0)));
    assert_eq!(doc.cursor(P1), "default");
    // Past the end of a paragraph's text.
    let one = rect(&doc, "one");
    doc.input(P1, Input::PointerMove(mouse(one.x + 390.0, one.y + 5.0, 0.0)));
    assert_eq!(doc.cursor(P1), "default");
}

#[test]
fn a_selection_stays_with_its_text_as_the_page_changes() {
    let mut doc = page();
    let one = rect(&doc, "one");
    drag(&mut doc, (one.x + 1.0, one.y + 5.0), (one.x + 390.0, one.y + 5.0));
    assert_eq!(doc.page_selection(P1).as_deref(), Some("Hello there world"));
    // The paragraph wraps: still all of it, on two lines.
    let p = id(&doc, "one");
    step(&mut doc, |doc| doc.set_class(p, "narrow", true));
    assert_eq!(doc.page_selection(P1).as_deref(), Some("Hello there world"));
    step(&mut doc, |doc| doc.set_class(p, "narrow", false));
    // Its text gets shorter: the selection with it.
    let text = doc.tree().node(p).first_child().unwrap();
    step(&mut doc, |doc| doc.set_text(text, "Hello"));
    assert_eq!(doc.page_selection(P1).as_deref(), Some("Hello"));
    // Selected rows scroll with their list.
    let r2 = rect(&doc, "r2");
    drag(&mut doc, (r2.x + 1.0, r2.y + 5.0), (r2.x + 390.0, r2.y + 5.0));
    assert_eq!(doc.page_selection(P1).as_deref(), Some("Row two"));
    let list = id(&doc, "list");
    step(&mut doc, |doc| doc.scroll_by(list, (0.0, 20.0)));
    step(&mut doc, |doc| doc.scroll_by(list, (0.0, -10.0)));
    // A second user's selection is theirs, in their color.
    let p2 = User::new(2).unwrap();
    let two = start(&doc, "two");
    step(&mut doc, |doc| {
        doc.input(p2, Input::PointerMove(mouse(two.0, two.1, 0.0)));
        let pointer = mouse(two.0, two.1, 0.0);
        doc.input(
            p2,
            Input::PointerDown {
                pointer,
                button: Button::Primary,
            },
        );
        doc.input(p2, Input::PointerMove(mouse(two.0 + 390.0, two.1, 0.1)));
        let pointer = mouse(two.0 + 390.0, two.1, 0.1);
        doc.input(
            p2,
            Input::PointerUp {
                pointer,
                button: Button::Primary,
            },
        );
    });
    assert_eq!(doc.page_selection(p2).as_deref(), Some("Second line here"));
    assert_eq!(doc.page_selection(P1).as_deref(), Some("Row two"));
    let colors: Vec<_> = doc.media.highlights.iter().map(|h| h.color).collect();
    assert_eq!(colors.len(), 2);
    assert_ne!(colors[0], colors[1]);
    step(&mut doc, |doc| doc.clear_page_selection(p2));
    assert_eq!(doc.media.highlights.len(), 1);
}
