//! The event log: what input did to the page's elements, kept as a list for a caller that reads it once a frame
//! (an immediate-mode layer, a widget toolkit) instead of acting on each [`crate::Response`] as it comes.
//!
//! It's off until [`Document::set_event_log`] turns it on, and costs nothing while off. Each [`Document::input`]
//! adds what it did; [`Document::drain_events`] takes them. Each [`Document::update`] adds where the page's keyframe
//! animations got to; [`Document::drain_animation_events`] takes those.

use std::sync::Arc;

use sprig_dom::NodeId;

use crate::{Document, KeyOutcome, Response, User};

/// Something one user's input did to an element: see [`Document::drain_events`].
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
    /// A text field's value changed: [`KeyOutcome::Edited`].
    Edited,
    /// Enter in a text field: [`KeyOutcome::Submitted`].
    Submitted,
    /// The user's focus moved to the element: [`KeyOutcome::Focused`].
    Focused,
    /// The user's primary button (or a touch) went down on the element, at this point on the page.
    Press { x: f32, y: f32 },
    /// The pointer moved, with the button still down on what it pressed, to this point on the page.
    Drag { x: f32, y: f32 },
    /// The press ended: let go, cancelled, or taken over by a scroll or a gesture. Whether it was a click is
    /// [`EventKind::Activated`]'s to say.
    Release,
}

/// Where a keyframe animation got to: see [`Document::drain_animation_events`]. As CSS's `animationstart`,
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

/// The log, and whether it's kept.
#[derive(Debug, Default)]
pub(crate) struct EventLog {
    pub on: bool,
    pub events: Vec<Event>,
}

impl Document {
    /// Turns the event log on or off: while it's on, each [`Document::input`] records what it did to the page's
    /// elements, for [`Document::drain_events`]. Turning it off drops what's logged.
    pub fn set_event_log(&mut self, on: bool) {
        self.events.on = on;
        if !on {
            self.events.events.clear();
        }
        self.animating.report(on, &self.media);
    }

    /// Moves the events logged since the last drain into `out`, oldest first (`out` isn't cleared first). Empty
    /// unless [`Document::set_event_log`] turned the log on.
    pub fn drain_events(&mut self, out: &mut Vec<Event>) {
        out.append(&mut self.events.events);
    }

    /// Moves where the page's keyframe animations got to since the last drain into `out`, oldest first (`out`
    /// isn't cleared first). Each [`Document::update`] works out what passed since the one before, so events are as
    /// timely as the updates. Empty unless [`Document::set_event_log`] turned the log on; animations already playing
    /// then are reported from where they are, with no [`AnimationEventKind::Start`].
    ///
    /// Elements removed from the page since report nothing, and neither do the user agent's own animations (the
    /// caret's blink).
    pub fn drain_animation_events(&mut self, out: &mut Vec<AnimationEvent>) {
        let tree = &self.tree;
        out.extend(
            self.animating
                .events
                .drain(..)
                .filter(|e| tree.element(e.node).is_some()),
        );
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
        let mut out = Vec::new();
        doc.drain_events(&mut out);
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
        assert!(drain(&mut doc).is_empty(), "drained");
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
    fn turning_off_drops_the_log() {
        let mut doc = doc();
        doc.set_event_log(true);
        down(&mut doc, 10.0, 10.0);
        doc.set_event_log(false);
        doc.set_event_log(true);
        assert!(drain(&mut doc).is_empty());
    }
}
