//! The event log: what input did to the page's elements, kept as a list for callers that read it once a frame
//! (an immediate-mode layer, a widget toolkit, a host's own code) instead of acting on each [`crate::Response`]
//! as it comes.
//!
//! It's off until [`Document::set_event_log`] turns it on, and costs nothing while off. Each [`Document::input`]
//! adds what it did, and [`Document::events`] lists what was added since the last [`Document::update`]; each
//! update adds where the page's keyframe animations got to, which [`Document::animation_events`] lists until the
//! next. Nothing takes them: every front end on the page reads the same frame's events, and each update starts
//! the next frame's.

use std::sync::Arc;

use sprig_dom::NodeId;

use crate::{Document, KeyOutcome, Response, User};

/// Something one user's input did to an element: see [`Document::events`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    /// Whose input it was.
    pub user: User,
    /// The element it happened to. For a press, a drag and a release, it's the deepest element under the
    /// pointer when it went down, and the caller looks up from it for what it cares about.
    pub node: NodeId,
    pub kind: EventKind,
}

/// What an [`Event`] was.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum EventKind {
    /// A button or link was activated, by a click, a key or a gamepad: [`KeyOutcome::Activated`].
    Activated,
    /// A text field's or slider's value changed, or a checkbox or radio button was checked or unchecked:
    /// [`KeyOutcome::Edited`].
    Edited,
    /// Enter in a text field: [`KeyOutcome::Submitted`].
    Submitted,
    /// The user's focus moved to the element: [`KeyOutcome::Focused`].
    Focused,
    /// The user's primary button (or a touch) went down on the element, at this point on the page, in the page
    /// pixels input comes in. [`Document::point_in`] and [`Document::fraction_in`] say where it is in an
    /// element's own box, wherever that's drawn.
    Press { x: f32, y: f32 },
    /// The pointer moved, with the button still down on what it pressed, to this point on the page, as
    /// [`EventKind::Press`] has it.
    Drag { x: f32, y: f32 },
    /// The press ended: let go, cancelled, or taken over by a scroll or a gesture. Whether it was a click is
    /// [`EventKind::Activated`]'s to say.
    Release,
    /// The element, `draggable`, started being dragged: [`Document::drag`] has what it carries, which
    /// [`Document::set_drag_data`] can still change.
    DragStart,
    /// A drag came over this drop target, which takes it: dropped now, it would land here.
    DragEnter,
    /// A drag left this drop target, or ended without landing on it.
    DragLeave,
    /// A drag was dropped on this drop target, at this point on the page: [`Document::dropped`] has what it
    /// carried.
    Drop { x: f32, y: f32 },
    /// The element's drag ended, dropped on a target or not (let go over nothing that takes it, or Escape).
    DragEnd { dropped: bool },
    /// A navigation key went down while the element had the user's focus, whatever the key then did: a widget
    /// that moves through its own items (a tree, a menu, a list) acts on it. Inside an element with
    /// `navkeys="app"`, the arrow keys, Home and End do nothing else. [`Document::modifiers`] has the modifier
    /// keys held.
    Key { key: crate::Key, shift: bool },
    /// The user's secondary button (the right mouse button, a pen's barrel button) went down on the element, at
    /// this point on the page: where a context menu opens.
    ContextMenu { x: f32, y: f32 },
}

/// Where a keyframe animation got to: see [`Document::animation_events`]. As CSS's `animationstart`,
/// `animationiteration`, `animationend` and `animationcancel`.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationEvent {
    /// The element it animates.
    pub node: NodeId,
    /// Its `@keyframes` rule's name.
    pub name: Arc<str>,
    pub kind: AnimationEventKind,
    /// Seconds of it played then, not counting its delay (CSS's `elapsedTime`): 0 as it starts (or how far in a
    /// negative delay starts it), where the iteration starting starts, its whole length as it ends, and where it
    /// was as it's cancelled.
    pub elapsed: f32,
}

/// What an [`AnimationEvent`] was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnimationEventKind {
    /// Its delay is over and it's playing (or it was applied partway, with a negative delay).
    Start,
    /// Another of its iterations began. One is reported for an update however many began since the last.
    Iteration,
    /// It played to its end (held there or not, by `animation-fill-mode`).
    End,
    /// It stopped before its end: the element's style no longer names it, or names another for each property.
    Cancel,
}

/// Where a reader of [`Document::events`] got to, so that one that runs more than once a frame (an
/// immediate-mode frame drawn twice, a toolkit updated after each handler) reads each event once. Plain data:
/// any front end keeps one, on any thread its document goes to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventCursor {
    frame: u64,
    read: usize,
    started: bool,
}

impl EventCursor {
    /// The events logged since this cursor last read: this frame's, or those of it added since.
    pub fn read<'d>(&mut self, doc: &'d Document) -> &'d [Event] {
        let all = &doc.events.events;
        let from = if self.started && self.frame == doc.events.frame {
            self.read.min(all.len())
        } else {
            0
        };
        *self = EventCursor {
            frame: doc.events.frame,
            read: all.len(),
            started: true,
        };
        &all[from..]
    }

    /// Whether `doc` has updated since this cursor last read: a new frame, with its own
    /// [`Document::animation_events`].
    pub fn new_frame(&self, doc: &Document) -> bool {
        !self.started || self.frame != doc.events.frame
    }
}

/// The log, and whether it's kept.
#[derive(Debug, Default)]
pub(crate) struct EventLog {
    pub on: bool,
    pub events: Vec<Event>,
    /// Which frame's events these are: one more at each update.
    pub frame: u64,
}

impl Document {
    /// Turns the event log on or off: while it's on, each [`Document::input`] records what it did to the page's
    /// elements, for [`Document::events`]. Turning it off drops what's logged; with several front ends on one
    /// page, any of them may have turned it on, so leave it on.
    pub fn set_event_log(&mut self, on: bool) {
        self.events.on = on;
        if !on {
            self.events.events.clear();
        }
        self.animating.report(on, &self.media);
    }

    /// What input did to the page's elements since the last [`Document::update`], oldest first: this frame's
    /// events, the same for every reader. Read them between the input and the update (as the app's frame runs);
    /// the update starts the next frame's list. A reader that runs more than once a frame reads with an
    /// [`EventCursor`]. Empty unless [`Document::set_event_log`] turned the log on.
    ///
    /// An event's node may have been removed since: its id is then stale, and the tree doesn't find it.
    pub fn events(&self) -> &[Event] {
        &self.events.events
    }

    /// Where the page's keyframe animations got to in the last [`Document::update`], oldest first, until the
    /// next. Each update works out what passed since the one before, so events are as timely as the updates.
    /// Empty unless [`Document::set_event_log`] turned the log on; animations already playing then are reported
    /// from where they are, with no [`AnimationEventKind::Start`].
    ///
    /// Elements removed from the page since report nothing, and neither do the user agent's own animations (the
    /// caret's blink).
    pub fn animation_events(&self) -> &[AnimationEvent] {
        &self.animating.events
    }

    /// Starts a frame's lists: what the last frame's readers had is let go of.
    pub(crate) fn next_frame_events(&mut self) {
        self.events.frame += 1;
        self.events.events.clear();
        self.animating.events.clear();
    }

    /// Lets go of animation events on elements no longer in the tree. (Input's events stay, for cursors' counts.)
    pub(crate) fn forget_events(&mut self) {
        let tree = &self.tree;
        self.animating.events.retain(|e| tree.get(e.node).is_some());
    }

    /// Logs what an input of `user`'s did: `pressed` is what their press was on before it (and `moved`, whether it
    /// was a pointer move), `r` what it returned.
    pub(crate) fn log_input(&mut self, user: User, pressed: Option<NodeId>, moved: bool, r: &Response) {
        let u = &self.users[user.index()];
        let now = u.press_target;
        let (x, y) = u.pointer.unwrap_or_default();
        let log = &mut self.events.events;
        let mut push = |node, kind| log.push(Event { user, node, kind });
        if let Some(n) = pressed
            && now != pressed
        {
            push(n, EventKind::Release);
        }
        match now {
            Some(n) if now != pressed => push(n, EventKind::Press { x, y }),
            Some(n) if moved && u.button_down => push(n, EventKind::Drag { x, y }),
            _ => {}
        }
        let (node, kind) = match r.outcome {
            KeyOutcome::Activated(n) => (n, EventKind::Activated),
            KeyOutcome::Edited(n) => (n, EventKind::Edited),
            KeyOutcome::Submitted(n) => (n, EventKind::Submitted),
            KeyOutcome::Focused(n) => (n, EventKind::Focused),
            _ => return,
        };
        push(node, kind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Button, Input, Pointer, Viewport};

    fn viewport() -> Viewport {
        Viewport {
            width: 400.0,
            height: 300.0,
            auto_height: false,
        }
    }

    const PAGE: &str = "<html><head><style>body { margin: 0 } button { display: block; width: 100px; \
        height: 40px } .track { width: 200px; height: 20px }</style></head><body><button id=b>Go</button>\
        <div class=track id=t><div id=k style='width: 10px; height: 20px'></div></div>\
        <input id=f></body></html>";

    fn doc() -> Document {
        let mut doc = Document::from_html("events.html", PAGE);
        doc.update(viewport());
        doc
    }

    fn id(doc: &Document, id: &str) -> NodeId {
        doc.element_by_id(id).unwrap()
    }

    fn drain(doc: &mut Document) -> Vec<Event> {
        let out = doc.events().to_vec();
        doc.update(viewport());
        out
    }

    fn down(doc: &mut Document, x: f32, y: f32) {
        doc.input(
            User::FIRST,
            Input::PointerDown {
                pointer: Pointer::mouse(x, y),
                button: Button::Primary,
            },
        );
    }

    fn up(doc: &mut Document, x: f32, y: f32) {
        doc.input(
            User::FIRST,
            Input::PointerUp {
                pointer: Pointer::mouse(x, y),
                button: Button::Primary,
            },
        );
    }

    fn kinds(events: &[Event]) -> Vec<(NodeId, EventKind)> {
        events.iter().map(|e| (e.node, e.kind)).collect()
    }

    #[test]
    fn off_until_turned_on() {
        let mut doc = doc();
        down(&mut doc, 10.0, 10.0);
        up(&mut doc, 10.0, 10.0);
        assert!(drain(&mut doc).is_empty());
    }

    #[test]
    fn a_click_is_press_release_activate() {
        let mut doc = doc();
        doc.set_event_log(true);
        let b = id(&doc, "b");
        doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(10.0, 10.0)));
        down(&mut doc, 10.0, 10.0);
        up(&mut doc, 10.0, 10.0);
        let b_text = doc.tree().node(b).first_child().unwrap();
        let events = drain(&mut doc);
        // The press lands on the deepest node under the pointer that's an element: the button.
        let pressed = events[0].node;
        assert!(pressed == b || pressed == b_text, "{events:?}");
        assert_eq!(
            kinds(&events),
            vec![
                (pressed, EventKind::Press { x: 10.0, y: 10.0 }),
                (b, EventKind::Focused),
                (pressed, EventKind::Release),
                (b, EventKind::Activated),
            ]
        );
        assert!(drain(&mut doc).is_empty(), "the update started the next frame's");
    }

    #[test]
    fn a_drag_follows_the_pointer_off_what_it_pressed() {
        let mut doc = doc();
        doc.set_event_log(true);
        let k = id(&doc, "k");
        down(&mut doc, 5.0, 50.0);
        doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(150.0, 52.0)));
        doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(300.0, 200.0)));
        up(&mut doc, 300.0, 200.0);
        assert_eq!(
            kinds(&drain(&mut doc)),
            vec![
                (k, EventKind::Press { x: 5.0, y: 50.0 }),
                (k, EventKind::Drag { x: 150.0, y: 52.0 }),
                (k, EventKind::Drag { x: 300.0, y: 200.0 }),
                (k, EventKind::Release),
            ]
        );
    }

    #[test]
    fn typing_is_edited() {
        let mut doc = doc();
        doc.set_event_log(true);
        let f = id(&doc, "f");
        doc.focus(User::FIRST, Some(f), crate::FocusFrom::Script);
        doc.input(User::FIRST, Input::Text("hi"));
        assert_eq!(kinds(&drain(&mut doc)), vec![(f, EventKind::Edited)]);
    }

    #[test]
    fn every_reader_reads_each_event_once() {
        let mut doc = doc();
        doc.set_event_log(true);
        let f = id(&doc, "f");
        let (mut im, mut widgets) = (EventCursor::default(), EventCursor::default());
        doc.focus(User::FIRST, Some(f), crate::FocusFrom::Script);
        doc.input(User::FIRST, Input::Text("a"));
        // Both read the frame's event; the first reading again, before more input, reads nothing.
        assert_eq!(kinds(im.read(&doc)), vec![(f, EventKind::Edited)]);
        assert!(im.read(&doc).is_empty());
        assert_eq!(kinds(widgets.read(&doc)), vec![(f, EventKind::Edited)]);
        // More input in the same frame: each reads just what's new.
        doc.input(User::FIRST, Input::Text("b"));
        assert_eq!(im.read(&doc).len(), 1);
        assert_eq!(widgets.read(&doc).len(), 1);
        assert_eq!(doc.events().len(), 2);
        // The update starts the next frame's list, and the cursors start on it.
        assert!(!im.new_frame(&doc));
        doc.update(viewport());
        assert!(im.new_frame(&doc));
        assert!(doc.events().is_empty());
        doc.input(User::FIRST, Input::Text("c"));
        assert_eq!(im.read(&doc).len(), 1);
        assert_eq!(widgets.read(&doc).len(), 1);
    }

    #[test]
    fn keys_go_to_the_focused_element() {
        let mut doc = Document::from_html(
            "keys.html",
            "<body style='margin: 0'><div id=tree navkeys=app><button id=a>A</button><button id=b>B</button>             </div><button id=c>C</button></body>",
        );
        doc.update(viewport());
        doc.set_event_log(true);
        let (a, c) = (id(&doc, "a"), id(&doc, "c"));
        doc.focus(User::FIRST, Some(a), crate::FocusFrom::Keyboard);
        // Inside `navkeys="app"`, an arrow is the app's: logged, and the focus stays.
        let r = doc.input(User::FIRST, Input::Key(crate::KeyEvent::down("ArrowDown", "ArrowDown")));
        assert!(r.taken);
        assert_eq!(doc.focused(User::FIRST), Some(a));
        let key = |key, shift| EventKind::Key { key, shift };
        assert_eq!(kinds(&drain(&mut doc)), vec![(a, key(crate::Key::Down, false))]);
        // Outside, it's logged and moves the focus as before.
        doc.focus(User::FIRST, Some(c), crate::FocusFrom::Keyboard);
        doc.input(
            User::FIRST,
            Input::Nav {
                key: crate::Key::Up,
                down: true,
                shift: false,
            },
        );
        let events = drain(&mut doc);
        assert_eq!(events[0].node, c);
        assert_eq!(events[0].kind, key(crate::Key::Up, false));
        assert_ne!(doc.focused(User::FIRST), Some(c));
    }

    #[test]
    fn the_secondary_button_asks_for_a_context_menu() {
        let mut doc = doc();
        doc.set_event_log(true);
        let b = id(&doc, "b");
        doc.input(
            User::FIRST,
            Input::PointerDown {
                pointer: Pointer::mouse(10.0, 10.0),
                button: Button::Secondary,
            },
        );
        let events = drain(&mut doc);
        let at = doc.tree().node(b).first_child().unwrap();
        assert!(events[0].node == b || events[0].node == at, "{events:?}");
        assert_eq!(events[0].kind, EventKind::ContextMenu { x: 10.0, y: 10.0 });
    }

    #[test]
    fn modifiers_follow_the_keys() {
        let mut doc = doc();
        let ctrl = crate::Modifiers::new(false, true, false, false);
        assert_eq!(doc.modifiers(User::FIRST), crate::Modifiers::NONE);
        doc.input(User::FIRST, Input::Key(crate::KeyEvent::down("Control", "ControlLeft")));
        assert_eq!(doc.modifiers(User::FIRST), ctrl);
        let up = crate::KeyEvent::down("Control", "ControlLeft").with_mods(ctrl);
        doc.input(User::FIRST, Input::Key(crate::KeyEvent { down: false, ..up }));
        assert_eq!(doc.modifiers(User::FIRST), crate::Modifiers::NONE);
        doc.input(User::FIRST, Input::Key(crate::KeyEvent::down("Shift", "ShiftLeft")));
        doc.input(User::FIRST, Input::Blur);
        assert_eq!(doc.modifiers(User::FIRST), crate::Modifiers::NONE);
    }

    #[test]
    fn turning_off_drops_the_log() {
        let mut doc = doc();
        doc.set_event_log(true);
        down(&mut doc, 10.0, 10.0);
        doc.set_event_log(false);
        doc.set_event_log(true);
        assert!(drain(&mut doc).is_empty());
    }
}
