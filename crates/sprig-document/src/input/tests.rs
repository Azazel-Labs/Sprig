use sprig_dom::NodeKind;

use super::*;
use crate::{Damage, Viewport};

fn viewport() -> Viewport {
    Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: false,
    }
}

const PAGE: &str = r#"<html><head><style>
    body { margin: 0; font-size: 14px }
    button { display: block; width: 100px; height: 30px; background: #ccc }
    button:hover { background: #888 }
    input { display: block; width: 200px; height: 24px }
    .list { height: 60px; overflow-y: scroll }
    .list p { margin: 0; height: 30px }
    .pad { touch-action: none }
    .grab { cursor: grab; height: 20px }
    a { display: block }
</style></head><body>
    <button id="b">Go</button>
    <input id="mail" type="email" placeholder="you@example.com">
    <div class="list" id="list"><p class="pad" id="pad">1</p><p>2</p><p>3</p><p>4</p></div>
    <div class="grab" id="g"></div>
    <a id="l" href="next.html">next</a>
    <input id="pw" type="password">
    <input id="name">
</body></html>"#;

fn page() -> Document {
    let mut doc = Document::from_html("input.html", PAGE);
    doc.update(viewport());
    doc
}

fn id(doc: &Document, id: &str) -> NodeId {
    doc.element_by_id(id).unwrap()
}

fn rect(doc: &Document, name: &str) -> Rect {
    doc.element_rect(id(doc, name)).unwrap()
}

fn center(doc: &Document, name: &str) -> (f32, f32) {
    let r = rect(doc, name);
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn at(x: f32, y: f32) -> Input<'static> {
    Input::PointerMove(Pointer::mouse(x, y))
}

fn down(x: f32, y: f32) -> Input<'static> {
    Input::PointerDown {
        pointer: Pointer::mouse(x, y),
        button: Button::Primary,
    }
}

fn up(x: f32, y: f32) -> Input<'static> {
    Input::PointerUp {
        pointer: Pointer::mouse(x, y),
        button: Button::Primary,
    }
}

/// A click of `user`'s mouse at a point.
fn click(doc: &mut Document, user: User, (x, y): (f32, f32)) -> Response {
    doc.input(user, at(x, y));
    doc.input(user, down(x, y));
    doc.input(user, up(x, y))
}

fn touch_down(id: u64, x: f32, y: f32, time: f64) -> Input<'static> {
    Input::PointerDown {
        pointer: Pointer::touch(id, x, y).at_time(time),
        button: Button::Primary,
    }
}

fn touch_move(id: u64, x: f32, y: f32, time: f64) -> Input<'static> {
    Input::PointerMove(Pointer::touch(id, x, y).at_time(time))
}

fn touch_up(id: u64, x: f32, y: f32, time: f64) -> Input<'static> {
    Input::PointerUp {
        pointer: Pointer::touch(id, x, y).at_time(time),
        button: Button::Primary,
    }
}

fn key(key: &'static str, code: &'static str) -> Input<'static> {
    Input::Key(KeyEvent::down(key, code))
}

fn with(key: &'static str, code: &'static str, mods: Modifiers) -> Input<'static> {
    Input::Key(KeyEvent::down(key, code).with_mods(mods))
}

fn ctrl() -> Modifiers {
    Modifiers::new(false, true, false, false)
}

fn nav(key: Key) -> Input<'static> {
    Input::Nav {
        key,
        down: true,
        shift: false,
    }
}

fn pad(button: PadButton, down: bool) -> Input<'static> {
    Input::Pad { button, down }
}

/// What a text field shows: its value, or its placeholder, with a composition in it.
fn shown(doc: &Document, field: NodeId) -> String {
    let text = doc.tree.descendants(field).find_map(|n| match &doc.tree.node(n).kind {
        NodeKind::Text(t) => Some(t.to_string()),
        _ => None,
    });
    text.unwrap_or_default()
}

/// Focuses text field `name` with a click, and types `text` into it.
fn type_into(doc: &mut Document, user: User, name: &str, text: &str) -> NodeId {
    let field = id(doc, name);
    click(doc, user, center(doc, name));
    assert_eq!(doc.editing(user), Some(field));
    doc.input(user, Input::Text(text));
    doc.update(viewport());
    field
}

/// The pointer hovers and clicks a button, which repaints and is activated; off every element but the body,
/// nothing is taken.
#[test]
fn pointer_hovers_and_clicks() {
    let mut doc = page();
    let u = User::FIRST;
    let b = id(&doc, "b");
    assert!(doc.input(u, at(10.0, 10.0)).taken);
    assert_eq!(doc.hovered(u), Some(b));
    assert!(matches!(doc.update(viewport()), Damage::Paint(_)));
    assert!(doc.input(u, down(10.0, 10.0)).taken);
    assert_eq!(doc.input(u, up(10.0, 10.0)).outcome, KeyOutcome::Activated(b));
    // Let go off what it went down on: no click.
    doc.input(u, down(10.0, 10.0));
    let r = doc.input(u, up(390.0, 290.0));
    assert_eq!((r.taken, r.outcome), (false, KeyOutcome::Ignored));
    assert!(!doc.input(u, at(390.0, 290.0)).taken);
    // Other buttons are taken over elements, and click nothing.
    let right = Input::PointerDown {
        pointer: Pointer::mouse(10.0, 10.0),
        button: Button::Secondary,
    };
    let r = doc.input(u, right);
    assert_eq!((r.taken, r.outcome), (true, KeyOutcome::Ignored));
    // Out of the window: nothing hovered.
    doc.input(u, Input::PointerLeave(Pointer::mouse(0.0, 0.0)));
    assert_eq!((doc.hovered(u), doc.pointer(u)), (None, None));
}

/// A click on a field focuses it for typing on the host's keyboard: text goes in, the field says where it is,
/// where the caret is and what it takes, a system prompt's value replaces it and submits, and Escape leaves it.
#[test]
fn fields_take_text_from_the_host() {
    let mut doc = page();
    let u = User::FIRST;
    let mail = id(&doc, "mail");
    assert_eq!(doc.text_input(u), None);
    doc.input(u, at(20.0, 40.0));
    assert_eq!(doc.cursor(u), "text");
    assert_eq!(doc.input(u, down(20.0, 40.0)).outcome, KeyOutcome::Focused(mail));
    doc.input(u, up(20.0, 40.0));
    let typing = doc.text_input(u).unwrap();
    assert_eq!((typing.field, typing.hints.mode), (mail, crate::InputMode::Email));
    assert_eq!(typing.rect.y, 30.0);
    assert_eq!(doc.input(u, Input::Text("a@b")).outcome, KeyOutcome::Edited(mail));
    doc.update(viewport());
    // The caret's after the text, within the field.
    let typing = doc.text_input(u).unwrap();
    assert!(typing.caret.x > typing.rect.x + 8.0 && typing.caret.x < typing.rect.right());
    assert!(typing.caret.y >= typing.rect.y && typing.caret.bottom() <= typing.rect.bottom());
    assert_eq!(
        doc.input(u, key("ArrowLeft", "ArrowLeft")).outcome,
        KeyOutcome::Caret(mail)
    );
    assert_eq!(doc.value(mail), Some("a@b"));
    assert_eq!(doc.commit_text(u, "me@here", true), KeyOutcome::Submitted(mail));
    assert_eq!(doc.value(mail), Some("me@here"));
    let escape = key("Escape", "Escape");
    assert!(doc.input(u, escape).taken);
    assert_eq!((doc.editing(u), doc.text_input(u)), (None, None));
    // Out of a field, Escape is the host's; so is text.
    assert!(!doc.input(u, escape).taken);
    assert!(!doc.input(u, Input::Text("x")).taken);
    // Typing on Sprig's keyboard instead, the host shows none of its own.
    doc.set_keyboard_mode(u, KeyboardMode::OnScreen);
    click(&mut doc, u, (20.0, 40.0));
    assert_eq!(doc.text_input(u), None);
}

/// The wheel scrolls the scroll container under the pointer while it can move, and what it can't take is the
/// host's.
#[test]
fn wheel_scrolls_what_is_under_the_pointer() {
    let mut doc = page();
    let u = User::FIRST;
    let list = id(&doc, "list");
    doc.input(u, at(20.0, 70.0));
    let r = doc.input(u, Input::Wheel { dx: 0.0, dy: 25.0 });
    assert!(r.taken);
    assert_eq!(doc.scroll_offset(list), (0.0, 25.0));
    doc.update(viewport());
    let r = doc.input(u, Input::Wheel { dx: 0.0, dy: 100.0 });
    assert_eq!(r.unscrolled, (0.0, 65.0));
    doc.update(viewport());
    assert_eq!(doc.scroll_offset(list), (0.0, 60.0));
    // At its end, the rest is the host's; so is a wheel over no scroll container.
    assert_eq!(doc.input(u, Input::Wheel { dx: 0.0, dy: 10.0 }).unscrolled, (0.0, 10.0));
    doc.input(u, at(390.0, 290.0));
    assert_eq!(
        doc.input(u, Input::Wheel { dx: 0.0, dy: -10.0 }).unscrolled,
        (0.0, -10.0)
    );
}

/// The pointer shows the `cursor` of what's under it, or what a browser shows for `auto`.
#[test]
fn cursors_follow_the_pointer() {
    let mut doc = page();
    let u = User::FIRST;
    assert_eq!(doc.cursor(u), "default");
    let g = rect(&doc, "g");
    doc.input(u, at(g.x + 5.0, g.y + 5.0));
    assert_eq!(doc.cursor(u), "grab");
    let l = rect(&doc, "l");
    doc.input(u, at(l.x + 2.0, l.y + 2.0));
    assert_eq!(doc.cursor(u), "pointer");
    doc.input(u, at(10.0, 10.0));
    assert_eq!(doc.cursor(u), "default");
}

/// Each user has a pointer of their own.
#[test]
fn users_point_apart() {
    let mut doc = page();
    let two = User::new(2).unwrap();
    let b = id(&doc, "b");
    doc.input(User::FIRST, at(10.0, 10.0));
    doc.input(two, at(390.0, 290.0));
    assert_eq!(doc.hovered(User::FIRST), Some(b));
    assert_ne!(doc.hovered(two), Some(b));
    doc.input(two, down(390.0, 290.0));
    assert_eq!(doc.input(User::FIRST, down(10.0, 10.0)).outcome, KeyOutcome::Focused(b));
    assert_eq!(doc.input(User::FIRST, up(10.0, 10.0)).outcome, KeyOutcome::Activated(b));
    assert_eq!(doc.input(two, up(390.0, 290.0)).outcome, KeyOutcome::Ignored);
}

/// A pen hovers and presses with what it knows: pressure, tilt, twist.
#[test]
fn pens_say_how_they_press() {
    let mut doc = page();
    let u = User::FIRST;
    let b = id(&doc, "b");
    let hover = Pointer::pen(10.0, 10.0, 0.0)
        .with_tilt(30.0, -10.0)
        .with_twist(45.0)
        .at_time(0.0);
    doc.input(u, Input::PointerMove(hover));
    assert_eq!(doc.hovered(u), Some(b));
    assert_eq!(doc.pointer(u), Some(hover));
    let pressed = hover.with_pressure(0.7);
    doc.input(
        u,
        Input::PointerDown {
            pointer: pressed,
            button: Button::Primary,
        },
    );
    assert_eq!(doc.pointer(u).unwrap().pressure, 0.7);
    assert_eq!(doc.pointers(u).collect::<Vec<_>>(), [(pressed, true)]);
    let r = doc.input(
        u,
        Input::PointerUp {
            pointer: pressed.with_pressure(0.0),
            button: Button::Primary,
        },
    );
    assert_eq!(r.outcome, KeyOutcome::Activated(b));
    // An eraser is the same pen.
    let eraser = Pointer::new(PointerKind::Eraser, 0, 10.0, 10.0);
    doc.input(u, Input::PointerMove(eraser));
    assert_eq!(doc.pointers(u).count(), 1);
}

/// A touch presses where it lands, and a tap focuses and clicks; once lifted, it hovers nothing.
#[test]
fn touches_tap() {
    let mut doc = page();
    let u = User::FIRST;
    let (b, mail) = (id(&doc, "b"), id(&doc, "mail"));
    // A touch has no hover until it's down.
    assert!(!doc.input(u, touch_move(7, 10.0, 10.0, 0.0)).taken);
    assert_eq!(doc.hovered(u), None);
    assert!(doc.input(u, touch_down(7, 10.0, 10.0, 0.0)).taken);
    assert_eq!(doc.hovered(u), Some(b));
    assert!(doc.tree.node(b).state.contains(sprig_dom::ElementState::ACTIVE));
    // Moving within the slop is still a tap.
    doc.input(u, touch_move(7, 13.0, 12.0, 0.05));
    assert_eq!(
        doc.input(u, touch_up(7, 13.0, 12.0, 0.1)).outcome,
        KeyOutcome::Activated(b)
    );
    assert_eq!(doc.focused(u), Some(b));
    assert_eq!(doc.hovered(u), None);
    let (x, y) = center(&doc, "mail");
    doc.input(u, touch_down(8, x, y, 1.0));
    assert_eq!(
        doc.focused(u),
        Some(b),
        "a touch focuses when it's lifted, not when it lands"
    );
    assert_eq!(doc.input(u, touch_up(8, x, y, 1.1)).outcome, KeyOutcome::Focused(mail));
    assert_eq!(doc.editing(u), Some(mail));
    // Taken away by the system: no click.
    doc.input(u, touch_down(9, 10.0, 10.0, 2.0));
    doc.input(u, Input::PointerCancel(Pointer::touch(9, 10.0, 10.0)));
    assert!(!doc.tree.node(b).state.contains(sprig_dom::ElementState::ACTIVE));
    assert_eq!(doc.hovered(u), None);
    assert_eq!(doc.pointers(u).count(), 0);
}

/// A touch that moves past the slop scrolls what it landed in, presses nothing, and flings on when it's let go
/// moving, until the scroll container's end.
#[test]
fn touches_drag_to_scroll_and_fling() {
    let mut doc = page();
    let u = User::FIRST;
    let list = id(&doc, "list");
    doc.input(u, touch_down(1, 20.0, 100.0, 0.0));
    doc.input(u, touch_move(1, 20.0, 95.0, 0.01));
    assert_eq!(doc.scroll_offset(list), (0.0, 0.0));
    let r = doc.input(u, touch_move(1, 20.0, 80.0, 0.02));
    assert!(r.taken);
    assert_eq!(doc.scroll_offset(list), (0.0, 20.0));
    assert!(!doc.tree.node(list).state.contains(sprig_dom::ElementState::ACTIVE));
    doc.input(u, touch_move(1, 20.0, 70.0, 0.03));
    assert_eq!(doc.scroll_offset(list), (0.0, 30.0));
    let r = doc.input(u, touch_up(1, 20.0, 70.0, 0.04));
    assert_eq!(r.outcome, KeyOutcome::Ignored);
    assert!(doc.is_animating(), "a fling glides on");
    doc.set_time(0.016);
    let (_, y) = doc.scroll_offset(list);
    assert!(y > 30.0 && y < 60.0, "{y}");
    doc.set_time(0.5);
    assert_eq!(doc.scroll_offset(list), (0.0, 60.0));
    assert!(!doc.is_animating());
    // A drag past the end is the host's to scroll the page by.
    doc.update(viewport());
    doc.input(u, touch_down(2, 20.0, 100.0, 1.0));
    let r = doc.input(u, touch_move(2, 20.0, 60.0, 1.1));
    assert_eq!(r.unscrolled, (0.0, 40.0));
    // A touch that stops a fling isn't a tap.
    doc.input(u, touch_up(2, 20.0, 60.0, 1.2));
    doc.input(u, touch_down(3, 20.0, 80.0, 2.0));
    doc.input(u, touch_move(3, 20.0, 110.0, 2.01));
    doc.input(u, touch_up(3, 20.0, 140.0, 2.02));
    assert!(doc.is_animating());
    let b = center(&doc, "b");
    doc.input(u, touch_down(4, b.0, b.1, 2.03));
    assert!(!doc.is_animating());
    assert_eq!(doc.input(u, touch_up(4, b.0, b.1, 2.04)).outcome, KeyOutcome::Ignored);
}

/// What `touch-action: none` is on keeps a touch's drag for the page: it hovers and presses as it moves, and
/// scrolls nothing.
#[test]
fn touch_action_keeps_drags_for_the_page() {
    let mut doc = page();
    let u = User::FIRST;
    let (list, pad, mail) = (id(&doc, "list"), id(&doc, "pad"), id(&doc, "mail"));
    // Far enough from the field above it that the touch isn't adjusted onto it.
    doc.input(u, touch_down(1, 20.0, 80.0, 0.0));
    assert_eq!(doc.hovered(u), Some(pad));
    assert!(doc.input(u, touch_move(1, 20.0, 40.0, 0.1)).taken);
    assert_eq!(doc.scroll_offset(list), (0.0, 0.0));
    assert!(doc.tree.is_inside(doc.hovered(u).unwrap(), mail));
    assert_eq!(doc.input(u, touch_up(1, 20.0, 40.0, 0.2)).outcome, KeyOutcome::Ignored);
    // Its pinch is the page's too.
    let r = doc.input(u, Input::Gesture(Gesture::at(20.0, 70.0).with_scale(1.5)));
    assert!(r.taken);
    assert_eq!(r.gesture.unwrap().scale, 1.5);
}

/// Two touches pan what's under them and pinch for the host; a host's own gestures do the same.
#[test]
fn two_touches_pan_and_pinch() {
    let mut doc = page();
    let u = User::FIRST;
    let list = id(&doc, "list");
    doc.input(u, touch_down(1, 20.0, 100.0, 0.0));
    assert!(doc.input(u, touch_down(2, 60.0, 100.0, 0.0)).taken);
    let r = doc.input(u, touch_move(2, 100.0, 90.0, 0.1));
    let g = r.gesture.unwrap();
    assert!((g.scale - 80.6 / 40.0).abs() < 0.01, "{}", g.scale);
    assert!(g.rotation < 0.0);
    assert_eq!(doc.scroll_offset(list), (0.0, 5.0));
    assert_eq!(r.unscrolled, (-20.0, 0.0));
    // A finger left over does nothing until it's lifted.
    doc.input(u, touch_up(2, 100.0, 90.0, 0.2));
    doc.input(u, touch_move(1, 20.0, 40.0, 0.3));
    assert_eq!(doc.scroll_offset(list), (0.0, 5.0));
    assert_eq!(doc.input(u, touch_up(1, 20.0, 40.0, 0.4)).outcome, KeyOutcome::Ignored);
    // A host's pinch is the host's to zoom by; its pan scrolls.
    let r = doc.input(u, Input::Gesture(Gesture::at(20.0, 100.0).with_scale(1.25)));
    assert_eq!((r.taken, r.gesture.unwrap().scale), (false, 1.25));
    let r = doc.input(u, Input::Gesture(Gesture::at(20.0, 100.0).with_pan(0.0, -20.0)));
    assert_eq!((r.taken, r.gesture), (true, None));
    assert_eq!(doc.scroll_offset(list), (0.0, 25.0));
}

/// Keys are read as a browser names them: shortcuts by letter on any layout, AltGr and dead keys typing, the
/// physical key when the layout's is unknown, and word and line moves.
#[test]
fn keys_work_on_any_layout() {
    let mut doc = page();
    let u = User::FIRST;
    let name = type_into(&mut doc, u, "name", "hello brave world");
    let sel = |doc: &Document| {
        let s = doc.selection(u).unwrap();
        (s.anchor, s.caret)
    };
    assert_eq!(
        doc.input(u, with("ArrowLeft", "ArrowLeft", ctrl())).outcome,
        KeyOutcome::Caret(name)
    );
    assert_eq!(sel(&doc), (12, 12));
    // Option on a Mac moves by words too.
    let alt = Modifiers::new(false, false, true, false);
    doc.input(u, with("ArrowLeft", "ArrowLeft", alt));
    assert_eq!(sel(&doc), (6, 6));
    doc.input(u, with("ArrowRight", "ArrowRight", ctrl()));
    assert_eq!(sel(&doc), (11, 11));
    let r = doc.input(u, with("Backspace", "Backspace", ctrl()));
    assert_eq!(r.outcome, KeyOutcome::Edited(name));
    assert_eq!(doc.value(name), Some("hello  world"));
    // Command+Left goes to the start; Shift+Ctrl+Right selects a word.
    let meta = Modifiers::new(false, false, false, true);
    doc.input(u, with("ArrowLeft", "ArrowLeft", meta));
    assert_eq!(sel(&doc), (0, 0));
    doc.input(
        u,
        with("ArrowRight", "ArrowRight", Modifiers::new(true, true, false, false)),
    );
    assert_eq!(sel(&doc), (0, 5));
    // Ctrl+A on a Cyrillic layout: its key is "ф", in KeyA's place.
    assert_eq!(doc.input(u, with("ф", "KeyA", ctrl())).outcome, KeyOutcome::Caret(name));
    assert_eq!(sel(&doc), (0, 12));
    // AltGr (Ctrl+Alt on Windows) types: taken, with its text after.
    let alt_gr = Modifiers::new(false, true, true, false);
    let r = doc.input(u, with("@", "KeyQ", alt_gr));
    assert_eq!((r.taken, r.outcome), (true, KeyOutcome::Ignored));
    doc.input(u, Input::Text("@"));
    assert_eq!(doc.value(name), Some("@"));
    // A dead key waits for its letter.
    assert!(doc.input(u, key("Dead", "BracketLeft")).taken);
    doc.input(u, Input::Text("é"));
    assert_eq!(doc.value(name), Some("@é"));
    // Unidentified keys are read by where they are.
    assert_eq!(
        doc.input(u, key("Unidentified", "Home")).outcome,
        KeyOutcome::Caret(name)
    );
    assert_eq!(sel(&doc), (0, 0));
    // Ctrl+Tab is the host's.
    assert!(!doc.input(u, with("Tab", "Tab", ctrl())).taken);
    // Out of a field, characters are the host's.
    doc.input(u, key("Escape", "Escape"));
    assert!(!doc.input(u, key("w", "KeyW")).taken);
}

/// Copy, cut and paste: the copied text is the host's to put on its clipboard, and a paste asks it for its own.
#[test]
fn clipboard_goes_through_the_host() {
    let mut doc = page();
    let u = User::FIRST;
    let name = type_into(&mut doc, u, "name", "secret");
    doc.input(u, with("a", "KeyA", ctrl()));
    assert_eq!(
        doc.input(u, with("c", "KeyC", ctrl())).outcome,
        KeyOutcome::Copied(name)
    );
    assert_eq!(doc.copied(), "secret");
    assert_eq!(doc.input(u, with("x", "KeyX", ctrl())).outcome, KeyOutcome::Cut(name));
    assert_eq!(doc.value(name), Some(""));
    assert_eq!(doc.input(u, with("v", "KeyV", ctrl())).outcome, KeyOutcome::Paste(name));
    doc.input(u, Input::Text("secret"));
    assert_eq!(doc.value(name), Some("secret"));
    // Shift+Delete cuts and Shift+Insert pastes, as on Windows.
    doc.input(u, nav(Key::SelectAll));
    let shift = Modifiers::new(true, false, false, false);
    assert_eq!(
        doc.input(u, with("Delete", "Delete", shift)).outcome,
        KeyOutcome::Cut(name)
    );
    assert_eq!(
        doc.input(u, with("Insert", "Insert", shift)).outcome,
        KeyOutcome::Paste(name)
    );
    // A password isn't copied.
    let pw = type_into(&mut doc, u, "pw", "hunter2");
    doc.input(u, with("a", "KeyA", ctrl()));
    assert_eq!(doc.input(u, with("c", "KeyC", ctrl())).outcome, KeyOutcome::Caret(pw));
    assert_eq!(doc.copied(), "secret");
}

/// A clipboard the test can read, shared with the document it's plugged into.
#[derive(Clone, Default)]
struct Board(std::sync::Arc<std::sync::Mutex<Option<String>>>);

impl Clipboard for Board {
    fn get_text(&mut self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }

    fn set_text(&mut self, text: &str) {
        *self.0.lock().unwrap() = Some(text.to_string());
    }
}

/// With a clipboard plugged in, Ctrl+C and Ctrl+X put their text on it and Ctrl+V types its text in, with no
/// help from the host; `copy`, `cut`, `paste` and `select_all` do the same for an app's menus.
#[test]
fn a_plugged_in_clipboard_copies_and_pastes() {
    let mut doc = page();
    let u = User::FIRST;
    let mut board = Board::default();
    doc.set_clipboard(Some(Box::new(board.clone())));
    let name = type_into(&mut doc, u, "name", "secret");
    doc.input(u, with("a", "KeyA", ctrl()));
    assert_eq!(
        doc.input(u, with("c", "KeyC", ctrl())).outcome,
        KeyOutcome::Copied(name)
    );
    assert_eq!(board.get_text().as_deref(), Some("secret"));
    assert_eq!(doc.input(u, with("x", "KeyX", ctrl())).outcome, KeyOutcome::Cut(name));
    assert_eq!(doc.value(name), Some(""));
    assert_eq!(
        doc.input(u, with("v", "KeyV", ctrl())).outcome,
        KeyOutcome::Edited(name)
    );
    assert_eq!(
        doc.input(u, with("v", "KeyV", ctrl())).outcome,
        KeyOutcome::Edited(name)
    );
    assert_eq!(doc.value(name), Some("secretsecret"));
    // The menu forms.
    assert_eq!(doc.select_all(u), KeyOutcome::Caret(name));
    assert_eq!(doc.cut(u), KeyOutcome::Cut(name));
    assert_eq!(board.get_text().as_deref(), Some("secretsecret"));
    assert_eq!(doc.paste(u, "typed"), KeyOutcome::Edited(name));
    assert_eq!(doc.value(name), Some("typed"));
    assert_eq!(doc.select_all(u), KeyOutcome::Caret(name));
    assert_eq!(doc.copy(u), KeyOutcome::Copied(name));
    assert_eq!(board.get_text().as_deref(), Some("typed"));
    // An empty clipboard pastes nothing.
    *board.0.lock().unwrap() = None;
    assert_eq!(doc.input(u, with("v", "KeyV", ctrl())).outcome, KeyOutcome::Caret(name));
    assert_eq!(doc.value(name), Some("typed"));
    // Out of a field there's nowhere to paste.
    doc.input(u, key("Escape", "Escape"));
    assert_eq!(doc.paste(u, "x"), KeyOutcome::Ignored);
    // Taken out, the host is asked again.
    doc.set_clipboard(None);
    let name = type_into(&mut doc, u, "name", "");
    assert_eq!(doc.input(u, with("v", "KeyV", ctrl())).outcome, KeyOutcome::Paste(name));
}

/// An input method's composition shows in the field, underlined, without being part of the value until it's
/// committed; it can be taken back, starts over a selection by deleting it, stays off in passwords, and moves
/// with another user's typing.
#[test]
fn input_methods_compose_in_the_field() {
    let mut doc = page();
    let u = User::FIRST;
    let name = type_into(&mut doc, u, "name", "ab");
    let compose = |text| Input::Compose { text, cursor: None };
    assert_eq!(doc.input(u, compose("n")).outcome, KeyOutcome::Caret(name));
    assert_eq!(doc.value(name), Some("ab"));
    assert_eq!(shown(&doc, name), "abn");
    assert_eq!(doc.composition(u), Some(("n", (1, 1))));
    doc.input(
        u,
        Input::Compose {
            text: "ni",
            cursor: Some((0, 1)),
        },
    );
    assert_eq!(doc.composition(u), Some(("ni", (0, 1))));
    doc.update(viewport());
    let mark = doc
        .tree
        .descendants(name)
        .find(|&n| {
            doc.tree
                .element(n)
                .is_some_and(|e| doc.atoms.name(e.tag) == "sprig-preedit")
        })
        .unwrap();
    assert!(doc.attr(mark, "class").is_some_and(|c| c.contains("on")));
    // Committed: in the value, in its place.
    doc.input(u, compose("你"));
    assert!(doc.input(u, Input::Text("你")).taken);
    assert_eq!((doc.value(name), doc.composition(u)), (Some("ab你"), None));
    assert_eq!(shown(&doc, name), "ab你");
    doc.update(viewport());
    assert!(doc.attr(mark, "class").is_none_or(|c| !c.contains("on")));
    // Taken back.
    doc.input(u, compose("x"));
    doc.input(u, compose(""));
    assert_eq!((shown(&doc, name).as_str(), doc.composition(u)), ("ab你", None));
    // Over a selection: it goes first.
    doc.input(u, nav(Key::SelectAll));
    assert_eq!(doc.input(u, compose("k")).outcome, KeyOutcome::Edited(name));
    assert_eq!((doc.value(name), shown(&doc, name).as_str()), (Some(""), "k"));
    // Another user typing before it moves it along.
    let two = User::new(2).unwrap();
    doc.input(u, Input::Text("ab"));
    doc.input(u, compose("z"));
    let c = center(&doc, "name");
    click(&mut doc, two, c);
    doc.input(two, nav(Key::Home));
    doc.input(two, Input::Text("12"));
    assert_eq!((doc.value(name), shown(&doc, name).as_str()), (Some("12ab"), "12abz"));
    // Leaving the field takes it back.
    doc.input(u, key("Escape", "Escape"));
    assert_eq!(shown(&doc, name), "12ab");
    // No input method in a password.
    type_into(&mut doc, u, "pw", "x");
    assert!(!doc.input(u, compose("y")).taken);
}

/// A double click selects a word and a triple click everything; a drag selects from where it went down.
#[test]
fn clicks_and_drags_select() {
    let mut doc = page();
    let u = User::FIRST;
    let name = type_into(&mut doc, u, "name", "hello brave world");
    let r = rect(&doc, "name");
    let (end, y) = (r.right() - 3.0, r.y + r.h / 2.0);
    let sel = |doc: &Document| doc.selection(u).unwrap().range();
    let click_at = |doc: &mut Document, time: f64| {
        let p = Pointer::mouse(end, y).at_time(time);
        let r = doc.input(
            u,
            Input::PointerDown {
                pointer: p,
                button: Button::Primary,
            },
        );
        doc.input(
            u,
            Input::PointerUp {
                pointer: p,
                button: Button::Primary,
            },
        );
        r
    };
    click_at(&mut doc, 1.0);
    assert_eq!(sel(&doc), 17..17);
    assert_eq!(click_at(&mut doc, 1.2).outcome, KeyOutcome::Caret(name));
    assert_eq!(sel(&doc), 12..17);
    click_at(&mut doc, 1.4);
    assert_eq!(sel(&doc), 0..17);
    // Too late to count with the last.
    click_at(&mut doc, 3.0);
    assert_eq!(sel(&doc), 17..17);
    doc.input(u, down(r.x + 4.0, y));
    let moved = doc.input(u, at(end, y));
    assert_eq!((moved.taken, moved.outcome), (true, KeyOutcome::Caret(name)));
    doc.input(u, up(end, y));
    assert_eq!(sel(&doc), 0..17);
    assert_eq!(doc.selection(u).unwrap().caret, 17);
}

/// Page keys, and arrows with nowhere to move the focus, scroll the scroll container of the focus or the
/// pointer; Space in a field types instead.
#[test]
fn keys_scroll() {
    let mut doc = page();
    let u = User::FIRST;
    let list = id(&doc, "list");
    doc.input(u, at(20.0, 100.0));
    assert_eq!(
        doc.input(u, key("PageDown", "PageDown")).outcome,
        KeyOutcome::Scrolled(list)
    );
    assert_eq!(doc.scroll_offset(list), (0.0, 52.5));
    assert_eq!(doc.input(u, key("End", "End")).outcome, KeyOutcome::Scrolled(list));
    assert_eq!(doc.scroll_offset(list), (0.0, 60.0));
    assert!(!doc.input(u, key("PageDown", "PageDown")).taken);
    doc.input(u, key("Home", "Home"));
    assert_eq!(doc.scroll_offset(list), (0.0, 0.0));
    type_into(&mut doc, u, "name", "a");
    doc.input(u, at(20.0, 100.0));
    assert_eq!(doc.input(u, key(" ", "Space")).outcome, KeyOutcome::Ignored);
    assert_eq!(doc.scroll_offset(list), (0.0, 0.0));
}

/// A gamepad moves the focus with the d-pad and the left stick (repeating while held), presses and
/// activates with South, goes back with East, steps the Tab order with the bumpers, and scrolls with the right
/// stick.
#[test]
fn gamepads_navigate() {
    let mut doc = page();
    let u = User::FIRST;
    let (b, mail, l, pw) = (id(&doc, "b"), id(&doc, "mail"), id(&doc, "l"), id(&doc, "pw"));
    assert_eq!(
        doc.input(u, pad(PadButton::RightBumper, true)).outcome,
        KeyOutcome::Focused(b)
    );
    // South presses a button while it's held, and activates it as it comes up.
    assert_eq!(doc.input(u, pad(PadButton::South, true)).outcome, KeyOutcome::Pressed);
    assert!(doc.tree.node(b).state.contains(sprig_dom::ElementState::ACTIVE));
    assert_eq!(
        doc.input(u, pad(PadButton::South, false)).outcome,
        KeyOutcome::Activated(b)
    );
    // A held direction repeats.
    assert_eq!(
        doc.input(u, pad(PadButton::Down, true)).outcome,
        KeyOutcome::Focused(mail)
    );
    assert!(doc.is_animating());
    doc.set_time(0.3);
    assert_eq!(doc.focused(u), Some(mail));
    doc.set_time(0.45);
    assert_eq!(doc.focused(u), Some(l));
    doc.set_time(0.5);
    assert_eq!(doc.focused(u), Some(l));
    doc.set_time(0.56);
    assert_eq!(doc.focused(u), Some(pw));
    doc.input(u, pad(PadButton::Down, false));
    assert!(!doc.is_animating());
    // The left stick: a direction once it's far enough, held until it's back near the middle.
    let stick = |value| Input::Axis {
        axis: PadAxis::LeftY,
        value,
    };
    assert_eq!(doc.input(u, stick(-0.7)).outcome, KeyOutcome::Focused(l));
    assert!(!doc.input(u, stick(-0.4)).taken);
    assert_eq!(doc.focused(u), Some(l));
    doc.input(u, stick(-0.1));
    assert!(!doc.is_animating());
    // South on a link activates it; on a field, it's Enter.
    assert_eq!(
        doc.input(u, pad(PadButton::South, true)).outcome,
        KeyOutcome::Activated(l)
    );
    doc.input(u, pad(PadButton::LeftBumper, true));
    assert_eq!(doc.editing(u), Some(mail));
    assert_eq!(
        doc.input(u, pad(PadButton::South, true)).outcome,
        KeyOutcome::Submitted(mail)
    );
    // While editing, North types a space and West deletes; East leaves the field.
    doc.input(u, pad(PadButton::North, true));
    assert_eq!(doc.value(mail), Some(" "));
    doc.input(u, pad(PadButton::West, true));
    assert_eq!(doc.value(mail), Some(""));
    assert!(doc.input(u, pad(PadButton::East, true)).taken);
    assert_eq!(doc.editing(u), None);
    // Start is the host's.
    assert!(!doc.input(u, pad(PadButton::Start, true)).taken);
    // The right stick scrolls what the pointer's over, faster the further it goes.
    let list = id(&doc, "list");
    doc.focus(u, None, FocusFrom::Script);
    doc.input(u, at(20.0, 100.0));
    doc.input(
        u,
        Input::Axis {
            axis: PadAxis::RightY,
            value: 1.0,
        },
    );
    doc.set_time(0.585);
    let (_, y) = doc.scroll_offset(list);
    assert!((y - 40.0).abs() < 0.5, "{y}");
    doc.input(
        u,
        Input::Axis {
            axis: PadAxis::RightY,
            value: 0.1,
        },
    );
    assert!(!doc.is_animating());
    assert_eq!(PadButton::standard(12), Some(PadButton::Up));
    assert_eq!(PadAxis::standard(3), Some(PadAxis::RightY));
}

/// Losing the input lets go of presses unclicked, stops held directions, and takes a composition back.
#[test]
fn blur_lets_go() {
    let mut doc = page();
    let u = User::FIRST;
    let b = id(&doc, "b");
    doc.input(u, at(10.0, 10.0));
    doc.input(u, down(10.0, 10.0));
    doc.input(u, Input::Blur);
    assert!(!doc.tree.node(b).state.contains(sprig_dom::ElementState::ACTIVE));
    assert_eq!(doc.input(u, up(10.0, 10.0)).outcome, KeyOutcome::Ignored);
    assert_eq!(doc.input(u, key(" ", "Space")).outcome, KeyOutcome::Pressed);
    doc.input(u, pad(PadButton::Down, true));
    doc.input(u, Input::Blur);
    assert!(!doc.is_animating());
    assert!(!doc.tree.node(b).state.contains(sprig_dom::ElementState::ACTIVE));
    let space_up = Input::Key(KeyEvent::up(" ", "Space"));
    assert_eq!(doc.input(u, space_up).outcome, KeyOutcome::Ignored);
    let name = type_into(&mut doc, u, "name", "a");
    doc.input(
        u,
        Input::Compose {
            text: "b",
            cursor: None,
        },
    );
    doc.input(u, Input::Blur);
    assert_eq!(shown(&doc, name), "a");
}

/// A mouse drags a scrollbar's thumb, scrolling as far as the thumb moves in its lane, and pressing the lane pages
/// toward where it's pressed, clicking nothing.
#[test]
fn mice_drag_thumbs_and_page_with_lanes() {
    let mut doc = page();
    let u = User::FIRST;
    let list = id(&doc, "list");
    let r = rect(&doc, "list");
    // 120px of rows in 60: the thumb is half the lane, 28px of the 56 inside its inset, at x 390 to 398.
    let x = r.x + r.w - 6.0;
    doc.input(u, at(x, r.y + 12.0));
    assert!(doc.input(u, down(x, r.y + 12.0)).taken);
    doc.input(u, at(x, r.y + 26.0));
    assert_eq!(doc.scroll_offset(list), (0.0, 30.0), "14px of 28 is half the range");
    doc.input(u, at(x, r.y + 200.0));
    assert_eq!(doc.scroll_offset(list), (0.0, 60.0), "held to the end");
    doc.input(u, up(x, r.y + 200.0));
    doc.update(viewport());
    // The thumb is at the lane's end now: pressing above it pages up by most of the view.
    doc.input(u, at(x, r.y + 5.0));
    assert!(doc.input(u, down(x, r.y + 5.0)).taken);
    doc.input(u, up(x, r.y + 5.0));
    assert_eq!(doc.scroll_offset(list), (0.0, 60.0 - 0.875 * 60.0));
    assert_eq!(doc.focused(u), None, "the lane takes the press");
    // Moving after the press drags nothing.
    doc.input(u, at(x, r.y + 50.0));
    assert_eq!(doc.scroll_offset(list), (0.0, 7.5));
}

/// A link in a line of text is under the pointer where its glyphs are: it shows a pointer, takes `:hover`, and
/// a click activates it; the text around it is its block's, and shows that it can be selected.
#[test]
fn links_in_text_are_hit_where_their_glyphs_are() {
    let html = r#"<html><head><style>
        body { margin: 0; font-size: 20px } a:hover { color: #ff0000 }
    </style></head><body><p id="p">Go <a id="l" href="next.html">on <b id="b">now</b></a> please</p></body></html>"#;
    let mut doc = Document::from_html("links.html", html);
    doc.update(viewport());
    let u = User::FIRST;
    let (l, b) = (id(&doc, "l"), id(&doc, "b"));
    let r = rect(&doc, "l");
    let inner = rect(&doc, "b");
    doc.input(u, at(r.x + 3.0, r.y + r.h / 2.0));
    assert_eq!((doc.hovered(u), doc.cursor(u)), (Some(l), "pointer"));
    assert!(doc.tree().node(l).state.contains(sprig_dom::ElementState::HOVER));
    doc.input(u, at(inner.x + inner.w / 2.0, inner.y + inner.h / 2.0));
    assert_eq!(
        (doc.hovered(u), doc.cursor(u)),
        (Some(b), "pointer"),
        "the innermost, in the link"
    );
    let mid = center(&doc, "b");
    assert_eq!(click(&mut doc, u, mid).outcome, KeyOutcome::Activated(l));
    doc.input(u, at(2.0, r.y + r.h / 2.0));
    // The paragraph's own text can be selected.
    assert_eq!((doc.hovered(u), doc.cursor(u)), (Some(id(&doc, "p")), "text"));
}
