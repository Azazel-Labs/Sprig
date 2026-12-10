//! Pointers: a mouse, touches, pens. A mouse or pen hovers, presses (focusing what it lands on) and clicks
//! (activating what it comes up on); in a text field it places the caret, drags a selection, and selects a
//! word or everything with a double or triple click. A touch has no hover: it presses where it lands, and a tap
//! focuses and clicks; once it moves further than a slop it scrolls instead (the scroll container under where
//! it started, or the page through [`super::Response::unscrolled`]), and flings when let go moving. A second
//! touch makes the two a gesture: they pan what's under them and pinch or turn, for the host. `touch-action`
//! on what a touch lands on keeps the drags it doesn't allow for the page: the touch then hovers and presses
//! as it moves, as a mouse dragging does. A mouse or pen drags a scrollbar's thumb, and pressing its lane
//! pages toward where it's pressed. Over text whose `user-select` is `text`, a mouse or pen selects it as in
//! a field: see [`crate::select`].

use sprig_dom::USERS;
use sprig_style::computed::TouchAction;

use super::{Button, Gesture, Pointer, PointerKind, Response};
use crate::focus::{KeyOutcome, User};
use crate::{Document, NodeId};

/// How soon and how near a click follows the last to count with it (a double or triple click).
/// (How near is [`crate::InputDistances::multi_click`].)
const MULTI_CLICK_TIME: f64 = 0.5;
/// A fling's time constant in seconds (its speed falls by e in it), the speed in pixels a second it needs to
/// start, and the speed it stops at.
const FLING_TAU: f32 = 0.325;
const FLING_START: f32 = 50.0;
const FLING_STOP: f32 = 10.0;
/// How much of a scroll container's view pressing its scrollbar's lane pages by.
const PAGE: f32 = 0.875;
/// How far back a drag's speed is measured, in seconds.
const SPEED_WINDOW: f64 = 0.1;

/// What a pressed pointer is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    /// Nothing yet: a touch within its slop, a mouse pressing.
    None,
    /// A touch scrolling this scroll container (or the page).
    Scroll(Option<NodeId>),
    /// A touch dragging for the page, where `touch-action` keeps it from scrolling.
    Free,
    /// A mouse or pen selecting in this text field.
    Select(NodeId),
    /// A mouse or pen selecting text on the page.
    SelectText,
    /// A mouse or pen dragging this scroll container's thumb, vertical or not (its [`Track::grab`]).
    Thumb(NodeId, bool),
    /// A pointer moving this slider.
    Range(NodeId),
    /// One of two touches making a gesture.
    Gesture,
    /// A touch left from a gesture: nothing more until it's lifted.
    Done,
    /// A mouse or pen pressing this `draggable` element: a drag once it moves far enough, a click if it doesn't.
    Lift(NodeId),
    /// A mouse or pen dragging this `draggable` element: see [`Document::drag`].
    Item(NodeId),
}

/// A pointer the document knows of: hovering, or pressed.
#[derive(Clone, Copy, Debug)]
struct Track {
    user: User,
    pointer: Pointer,
    down: bool,
    /// Where it went down, what it went down on, and what `touch-action` allows there.
    start: (f32, f32),
    origin: Option<NodeId>,
    allowed: TouchAction,
    drag: Drag,
    /// How far along a thumb it took it, in pixels from the thumb's start, while it drags one.
    grab: f32,
    /// Whether its touch only stopped a fling: it's no tap.
    stopped_fling: bool,
    /// Its last few places while down, with their times, for its speed.
    samples: [(f64, f32, f32); 4],
    sampled: usize,
}

/// A let-go drag still scrolling.
#[derive(Clone, Copy, Debug)]
struct Fling {
    user: User,
    scroller: Option<NodeId>,
    /// In pixels a second, in the direction it scrolls.
    v: (f32, f32),
}

/// A user's last click, to count the next with it.
#[derive(Clone, Copy, Debug, Default)]
struct Clicks {
    time: f64,
    at: (f32, f32),
    count: u8,
}

#[derive(Debug, Default)]
pub(super) struct Pointers {
    tracks: Vec<Track>,
    flings: Vec<Fling>,
    clicks: [Clicks; USERS as usize],
    /// Each user's pointer's last state.
    latest: [Option<Pointer>; USERS as usize],
    /// What flings and the right stick scrolled that no scroll container took: see
    /// [`Document::take_unscrolled`].
    pub(super) unscrolled: (f32, f32),
}

impl Pointers {
    pub(super) fn moving(&self) -> bool {
        !self.flings.is_empty()
    }
}

/// `delta` along what `allowed` lets a touch pan.
fn along(delta: (f32, f32), allowed: TouchAction) -> (f32, f32) {
    (
        if allowed.pan_x { delta.0 } else { 0.0 },
        if allowed.pan_y { delta.1 } else { 0.0 },
    )
}

/// A track's speed, from its samples within the window before its last.
fn speed(t: &Track) -> (f32, f32) {
    let n = t.sampled.min(t.samples.len());
    if n < 2 {
        return (0.0, 0.0);
    }
    let at = |k: usize| t.samples[(t.sampled - k) % t.samples.len()];
    let newest = at(1);
    let mut oldest = newest;
    for k in 2..=n {
        let s = at(k);
        if newest.0 - s.0 > SPEED_WINDOW {
            break;
        }
        oldest = s;
    }
    let dt = (newest.0 - oldest.0) as f32;
    if dt <= 1e-4 {
        return (0.0, 0.0);
    }
    ((newest.1 - oldest.1) / dt, (newest.2 - oldest.2) / dt)
}

impl Document {
    /// `p`'s time, or the document's clock when the host didn't say.
    fn event_time(&self, p: &Pointer) -> f64 {
        if p.time.is_nan() { self.media.time } else { p.time }
    }

    /// The track of `user`'s pointer `p`, made if it's new, with `p` as its state.
    fn track(&mut self, user: User, p: Pointer) -> usize {
        self.input.pointers.latest[user.index()] = Some(p);
        let tracks = &mut self.input.pointers.tracks;
        if let Some(i) = tracks.iter().position(|t| t.user == user && t.pointer.same(&p)) {
            tracks[i].pointer = p;
            return i;
        }
        tracks.push(Track {
            user,
            pointer: p,
            down: false,
            start: (p.x, p.y),
            origin: None,
            allowed: TouchAction::AUTO,
            drag: Drag::None,
            grab: 0.0,
            stopped_fling: false,
            samples: [(0.0, 0.0, 0.0); 4],
            sampled: 0,
        });
        tracks.len() - 1
    }

    fn find_track(&self, user: User, p: &Pointer) -> Option<usize> {
        let tracks = &self.input.pointers.tracks;
        tracks.iter().position(|t| t.user == user && t.pointer.same(p))
    }

    /// Records track `i`'s place now, for its speed.
    fn sample(&mut self, i: usize) {
        let p = self.input.pointers.tracks[i].pointer;
        let time = self.event_time(&p);
        let t = &mut self.input.pointers.tracks[i];
        let len = t.samples.len();
        t.samples[t.sampled % len] = (time, p.x, p.y);
        t.sampled += 1;
    }

    /// Another touch of `user`'s that's down, than track `i`.
    fn other_touch(&self, user: User, i: usize) -> Option<usize> {
        let tracks = &self.input.pointers.tracks;
        (0..tracks.len()).find(|&j| {
            let t = &tracks[j];
            j != i && t.user == user && t.down && t.pointer.kind == PointerKind::Touch
        })
    }

    pub(super) fn pointer_move(&mut self, user: User, p: Pointer) -> Response {
        let last = self.find_track(user, &p).map(|i| self.input.pointers.tracks[i].pointer);
        let i = self.track(user, p);
        let t = self.input.pointers.tracks[i];
        if t.down {
            self.sample(i);
        }
        if p.kind == PointerKind::Touch {
            if !t.down {
                // A touch has no hover.
                return Response::IGNORED;
            }
            return self.touch_move(user, i, last.unwrap_or(p));
        }
        self.users[user.index()].pointer = Some((p.x, p.y));
        let mut r = self.hover_pointer(user);
        if let Drag::Select(field) = t.drag {
            if self.pointer_drag_in_field(user, field, p.x, p.y) {
                r.outcome = KeyOutcome::Caret(field);
            }
            r.taken = true;
        }
        if let Drag::Thumb(node, vertical) = t.drag {
            self.drag_thumb(node, vertical, (p.x, p.y), t.grab);
            r.taken = true;
        }
        if let Drag::Range(node) = t.drag {
            if self.range_to(node, p.x, p.y) {
                r.outcome = KeyOutcome::Edited(node);
            }
            r.taken = true;
        }
        if let Drag::Lift(node) = t.drag
            && (p.x - t.start.0).hypot(p.y - t.start.1) > self.density.drag_px
        {
            // A drag, not a click.
            self.cancel_press(user);
            self.input.pointers.tracks[i].drag = Drag::Item(node);
            self.start_element_drag(user, node, t.start, (p.x, p.y));
            r.taken = true;
        } else if let Drag::Item(_) = t.drag {
            self.move_drag(user, (p.x, p.y));
            r.taken = true;
        }
        if t.drag == Drag::SelectText {
            // A pointer that barely moves while it clicks selects nothing.
            let far = (p.x - t.start.0).hypot(p.y - t.start.1) > self.density.multi_click_px;
            if far || self.has_page_selection(user) {
                self.drag_page_selection(user, p.x, p.y);
            }
            r.taken = true;
        }
        r
    }

    /// The scrollbar at `at`, page coordinates, of the scroll containers `origin` is in, innermost first (itself
    /// first): the container, and the bar where it is on the page.
    fn scrollbar_at(&self, origin: Option<NodeId>, at: (f32, f32)) -> Option<(NodeId, sprig_paint::Scrollbar)> {
        let mut next = origin;
        while let Some(n) = next {
            next = self.tree.node(n).parent();
            let Some(bar) = self
                .scrollbars_of(n)
                .into_iter()
                .flatten()
                .find(|b| b.lane.contains(at.0, at.1))
            else {
                continue;
            };
            return Some((n, bar));
        }
        None
    }

    /// Scroll container `node`'s scrollbars where they are on the page, as [`sprig_paint::scrollbars`] has them.
    fn scrollbars_of(&self, node: NodeId) -> [Option<sprig_paint::Scrollbar>; 2] {
        let Some(&range) = self.media.scroll_range.get(&node) else {
            return [None, None];
        };
        let Some((frame, _)) = self.current.as_ref() else {
            return [None, None];
        };
        let (Some(style), Some(b), Some(rect)) = (
            frame.styles.get(node),
            frame.layout.box_of(node),
            self.element_rect(node),
        ) else {
            return [None, None];
        };
        if style.visibility != sprig_style::computed::Visibility::Visible {
            return [None, None];
        }
        let mut padding = b.padding_box();
        padding.x += rect.x - b.rect.x;
        padding.y += rect.y - b.rect.y;
        sprig_paint::scrollbars(padding, self.media.scroll_offset(node), range, style)
    }

    /// A mouse or pen pressing on a scrollbar at `at`: on its thumb, it drags it (track `i`); on its lane, it
    /// pages toward where it's pressed.
    fn press_scrollbar(&mut self, i: usize, node: NodeId, bar: sprig_paint::Scrollbar, at: (f32, f32)) -> Response {
        let (p, start, len) = if bar.vertical {
            (at.1, bar.thumb.y, bar.thumb.h)
        } else {
            (at.0, bar.thumb.x, bar.thumb.w)
        };
        if (start..start + len).contains(&p) {
            let t = &mut self.input.pointers.tracks[i];
            t.drag = Drag::Thumb(node, bar.vertical);
            t.grab = p - start;
        } else if let Some((frame, _)) = self.current.as_ref()
            && let Some(b) = frame.layout.box_of(node)
        {
            let pad = b.padding_box();
            let page = PAGE * if bar.vertical { pad.h } else { pad.w } * if p < start { -1.0 } else { 1.0 };
            let (x, y) = self.media.scroll_offset(node);
            let to = if bar.vertical { (x, y + page) } else { (x + page, y) };
            self.scroll_to(node, to);
            self.input.pointers.tracks[i].drag = Drag::Done;
        }
        Response::over(true)
    }

    /// Drags scroll container `node`'s thumb so the point it was taken at is under `at`.
    fn drag_thumb(&mut self, node: NodeId, vertical: bool, at: (f32, f32), grab: f32) {
        let Some(bar) = self
            .scrollbars_of(node)
            .into_iter()
            .flatten()
            .find(|b| b.vertical == vertical)
        else {
            return;
        };
        let Some(&(rx, ry)) = self.media.scroll_range.get(&node) else {
            return;
        };
        let (p, start, len, lane, range) = if vertical {
            (at.1, bar.thumb.y, bar.thumb.h, bar.lane.h, ry)
        } else {
            (at.0, bar.thumb.x, bar.thumb.w, bar.lane.w, rx)
        };
        let travel = lane - 2.0 * sprig_paint::SCROLLBAR_INSET - len;
        if travel <= 0.0 {
            return;
        }
        let by = (p - grab - start) * range / travel;
        let (x, y) = self.media.scroll_offset(node);
        self.scroll_to(node, if vertical { (x, y + by) } else { (x + by, y) });
    }

    fn touch_move(&mut self, user: User, i: usize, last: Pointer) -> Response {
        let t = self.input.pointers.tracks[i];
        let p = t.pointer;
        if let Some(j) = self.other_touch(user, i) {
            return self.touch_gesture(user, i, j, last);
        }
        match t.drag {
            Drag::None => {
                let (dx, dy) = (p.x - t.start.0, p.y - t.start.1);
                if dx.hypot(dy) < self.density.slop_px {
                    return Response::over(t.origin.is_some_and(|n| !self.fills_page(n)));
                }
                // A touch moving along a slider moves it; one moving across it scrolls.
                if dx.abs() > dy.abs()
                    && let Some(range) = t.origin.and_then(|o| self.range_at(o))
                {
                    self.cancel_press(user);
                    self.input.pointers.tracks[i].drag = Drag::Range(range);
                    let edited = self.range_to(range, p.x, p.y);
                    return Response {
                        taken: true,
                        outcome: if edited {
                            KeyOutcome::Edited(range)
                        } else {
                            KeyOutcome::Ignored
                        },
                        ..Response::IGNORED
                    };
                }
                let pans = if dx.abs() > dy.abs() {
                    t.allowed.pan_x
                } else {
                    t.allowed.pan_y
                };
                if pans {
                    // A scroll, not a tap.
                    self.cancel_press(user);
                    self.input.pointers.tracks[i].drag = Drag::Scroll(None);
                    return self.drag_scroll(i, (-dx, -dy));
                }
                self.input.pointers.tracks[i].drag = Drag::Free;
                self.touch_free(user, p)
            }
            Drag::Scroll(_) => self.drag_scroll(i, (last.x - p.x, last.y - p.y)),
            Drag::Free => self.touch_free(user, p),
            Drag::Range(node) => {
                let edited = self.range_to(node, p.x, p.y);
                Response {
                    taken: true,
                    outcome: if edited {
                        KeyOutcome::Edited(node)
                    } else {
                        KeyOutcome::Ignored
                    },
                    ..Response::IGNORED
                }
            }
            Drag::Select(_)
            | Drag::SelectText
            | Drag::Thumb(..)
            | Drag::Gesture
            | Drag::Done
            | Drag::Lift(_)
            | Drag::Item(_) => Response::over(true),
        }
    }

    /// Two touches of `user`'s moving: track `i` moved from `last`, track `j` stayed.
    fn touch_gesture(&mut self, user: User, i: usize, j: usize, last: Pointer) -> Response {
        let (p, o) = (
            self.input.pointers.tracks[i].pointer,
            self.input.pointers.tracks[j].pointer,
        );
        let allowed = self.input.pointers.tracks[i]
            .allowed
            .and(self.input.pointers.tracks[j].allowed);
        let mid = |a: &Pointer| ((a.x + o.x) / 2.0, (a.y + o.y) / 2.0);
        let apart = |a: &Pointer| (a.x - o.x).hypot(a.y - o.y);
        let angle = |a: &Pointer| (a.y - o.y).atan2(a.x - o.x);
        let (c0, c1) = (mid(&last), mid(&p));
        let (d0, d1) = (apart(&last), apart(&p));
        let mut turn = (angle(&p) - angle(&last)).to_degrees();
        if turn > 180.0 {
            turn -= 360.0;
        } else if turn < -180.0 {
            turn += 360.0;
        }
        let pan = along((c1.0 - c0.0, c1.1 - c0.1), allowed);
        let g = Gesture {
            x: c1.0,
            y: c1.1,
            pan,
            scale: if d0 > 0.0 { d1 / d0 } else { 1.0 },
            rotation: turn,
        };
        let mut r = self.gesture(user, g);
        r.taken = true;
        r
    }

    /// A touch dragging for the page: it hovers (and presses) what it's over, as a mouse dragging does.
    fn touch_free(&mut self, user: User, p: Pointer) -> Response {
        self.users[user.index()].pointer = Some((p.x, p.y));
        self.hover_pointer(user);
        Response::over(true)
    }

    /// Track `i`'s touch scrolling by `delta`: the scroll container it's moving, or the first that can move that
    /// way from where it went down.
    fn drag_scroll(&mut self, i: usize, delta: (f32, f32)) -> Response {
        let t = self.input.pointers.tracks[i];
        let delta = along(delta, t.allowed);
        let n = match t.drag {
            Drag::Scroll(Some(n)) => Some(n),
            _ => self.scroller_from(t.origin, delta),
        };
        let rest = match n {
            Some(n) => {
                self.input.pointers.tracks[i].drag = Drag::Scroll(Some(n));
                self.scroll_taking(n, delta)
            }
            None => delta,
        };
        Response {
            taken: true,
            unscrolled: rest,
            ..Response::IGNORED
        }
    }

    /// Lets go of `user`'s press without clicking it.
    fn cancel_press(&mut self, user: User) {
        let u = &mut self.users[user.index()];
        u.press_target = None;
        u.button_down = false;
        self.set_pressed(user, None);
    }

    pub(super) fn pointer_down(&mut self, user: User, p: Pointer, button: Button) -> Response {
        let u = user.index();
        let i = self.track(user, p);
        let at = (p.x, p.y);
        let touch = p.kind == PointerKind::Touch;
        if button != Button::Primary {
            // Not the page's: no context menu or autoscroll. Taken over its elements.
            if !touch {
                self.users[u].pointer = Some(at);
                self.hover_pointer(user);
            }
            let over = self.hit_test(p.x, p.y);
            return Response::over(over.is_some_and(|n| !self.fills_page(n)));
        }
        let origin = self.hit_test(p.x, p.y);
        // An open select's list closes when a press lands outside it.
        self.close_selects_outside(origin);
        let allowed = self.touch_action_of(origin);
        let t = &mut self.input.pointers.tracks[i];
        t.down = true;
        t.start = at;
        t.origin = origin;
        t.allowed = allowed;
        t.drag = Drag::None;
        t.stopped_fling = false;
        t.sampled = 0;
        self.sample(i);
        if touch {
            if self.other_touch(user, i).is_some() {
                // A second finger: what the first was doing becomes a gesture.
                self.cancel_press(user);
                for t in self.input.pointers.tracks.iter_mut() {
                    if t.user == user && t.down && t.pointer.kind == PointerKind::Touch {
                        t.drag = Drag::Gesture;
                    }
                }
                return Response::over(true);
            }
            let flings = &mut self.input.pointers.flings;
            let before = flings.len();
            flings.retain(|f| f.user != user);
            let stopped = flings.len() != before;
            self.input.pointers.tracks[i].stopped_fling = stopped;
            self.users[u].pointer = Some(at);
            let r = self.hover_pointer(user);
            if !stopped {
                let hovered = self.hovered(user);
                let ui = &mut self.users[u];
                ui.button_down = true;
                ui.press_target = hovered;
                self.set_pressed(user, hovered);
            }
            return Response::over(r.taken || stopped);
        }
        self.users[u].pointer = Some(at);
        self.hover_pointer(user);
        if let Some((node, bar)) = self.scrollbar_at(origin, at) {
            return self.press_scrollbar(i, node, bar, at);
        }
        let time = self.event_time(&p);
        let c = &mut self.input.pointers.clicks[u];
        let near = (c.at.0 - at.0).hypot(c.at.1 - at.1) <= self.density.multi_click_px;
        let again = c.count > 0 && time - c.time <= MULTI_CLICK_TIME && near;
        c.count = if again { c.count % 3 + 1 } else { 1 };
        c.time = time;
        c.at = at;
        let count = c.count;
        let mut r = self.press(user, true);
        let field = self
            .focused(user)
            .filter(|&n| self.is_text_field(n) && origin.is_some_and(|o| self.tree.is_inside(o, n)));
        if let Some(range) = origin.and_then(|o| self.range_at(o)) {
            // A slider jumps to the pointer, and follows it while it's held.
            self.clear_page_selection(user);
            self.input.pointers.tracks[i].drag = Drag::Range(range);
            if self.range_to(range, p.x, p.y) {
                r.outcome = KeyOutcome::Edited(range);
            }
            r.taken = true;
        } else if let Some(field) = field {
            self.clear_page_selection(user);
            self.input.pointers.tracks[i].drag = Drag::Select(field);
            if count > 1 && self.select_word(user, count == 3) && r.outcome == KeyOutcome::Ignored {
                r.outcome = KeyOutcome::Caret(field);
            }
            r.taken = true;
        } else if let Some(node) = origin.and_then(|o| self.draggable_at(o)) {
            self.clear_page_selection(user);
            self.input.pointers.tracks[i].drag = Drag::Lift(node);
            r.taken = true;
        } else if origin.is_some_and(|o| self.start_page_selection(user, o, p.x, p.y, count)) {
            self.input.pointers.tracks[i].drag = Drag::SelectText;
        } else {
            self.clear_page_selection(user);
        }
        r
    }

    pub(super) fn pointer_up(&mut self, user: User, p: Pointer, button: Button) -> Response {
        let u = user.index();
        self.input.pointers.latest[u] = Some(p);
        let Some(i) = self.find_track(user, &p) else {
            return Response::IGNORED;
        };
        self.input.pointers.tracks[i].pointer = p;
        if button != Button::Primary {
            let over = self.hit_test(p.x, p.y);
            return Response::over(over.is_some_and(|n| !self.fills_page(n)));
        }
        if !self.input.pointers.tracks[i].down {
            return Response::IGNORED;
        }
        self.input.pointers.tracks[i].down = false;
        self.sample(i);
        let t = self.input.pointers.tracks[i];
        if p.kind != PointerKind::Touch {
            self.input.pointers.tracks[i].drag = Drag::None;
            self.users[u].pointer = Some((p.x, p.y));
            self.hover_pointer(user);
            if let Drag::Item(_) = t.drag {
                // Dropped, not clicked.
                self.move_drag(user, (p.x, p.y));
                let outcome = self.drop_drag(user).outcome;
                return Response::taken(outcome);
            }
            // Text selected isn't a click: a link it was dragged over isn't followed.
            if t.drag == Drag::SelectText && self.settle_page_selection(user) {
                self.cancel_press(user);
                return Response::over(true);
            }
            return self.press(user, false);
        }
        let r = match t.drag {
            Drag::None if !t.stopped_fling => {
                // A tap: focus where it landed, then click.
                let down = self.press(user, true);
                let up = self.press(user, false);
                Response {
                    taken: down.taken || up.taken,
                    outcome: if up.outcome != KeyOutcome::Ignored {
                        up.outcome
                    } else {
                        down.outcome
                    },
                    ..Response::IGNORED
                }
            }
            Drag::Free => self.press(user, false),
            Drag::Scroll(scroller) => {
                let (vx, vy) = speed(&t);
                let v = along((-vx, -vy), t.allowed);
                if v.0.hypot(v.1) >= FLING_START {
                    self.input.pointers.flings.push(Fling { user, scroller, v });
                }
                Response::over(true)
            }
            _ => Response::over(true),
        };
        self.input.pointers.tracks.remove(i);
        if self.other_touch(user, usize::MAX).is_none() {
            // A touch has no hover once it's lifted.
            self.users[u].pointer = None;
            self.set_hovered(user, None);
            self.cancel_press(user);
        } else {
            for t in self.input.pointers.tracks.iter_mut() {
                if t.user == user && t.drag == Drag::Gesture {
                    t.drag = Drag::Done;
                }
            }
        }
        r
    }

    /// `user`'s pointer `p` left the page (or, `cancel`led, was taken away mid-press).
    pub(super) fn pointer_gone(&mut self, user: User, p: Pointer, cancel: bool) -> Response {
        let u = user.index();
        let Some(i) = self.find_track(user, &p) else {
            return Response::IGNORED;
        };
        let t = self.input.pointers.tracks[i];
        if t.down && !cancel {
            // Dragged out of the window: still pressed, until it comes up.
            return Response::IGNORED;
        }
        self.input.pointers.tracks.remove(i);
        if t.down {
            self.cancel_press(user);
        }
        if let Drag::Item(_) = t.drag {
            self.cancel_drag(user);
        }
        let others = self.input.pointers.tracks.iter().any(|o| o.user == user);
        if !others {
            self.input.pointers.latest[u] = None;
            self.users[u].pointer = None;
            self.set_hovered(user, None);
        }
        Response::IGNORED
    }

    /// Lets go of every press and drag of `user`'s pointers, unclicked, and stops their flings.
    pub(super) fn release_pointers(&mut self, user: User) {
        self.cancel_press(user);
        let p = &mut self.input.pointers;
        p.tracks
            .retain(|t| t.user != user || t.pointer.kind != PointerKind::Touch);
        for t in p.tracks.iter_mut().filter(|t| t.user == user) {
            t.down = false;
            t.drag = Drag::None;
        }
        p.flings.retain(|f| f.user != user);
    }

    /// Presses `user`'s primary button where their pointer is (`down`), or lets it go: down presses
    /// (`:active`) what's hovered and focuses what it lands on; up activates what it went down on, if it's let
    /// go over it.
    fn press(&mut self, user: User, down: bool) -> Response {
        let hovered = self.hovered(user);
        let u = &mut self.users[user.index()];
        u.button_down = down;
        let at = u.pointer;
        if down {
            u.press_target = hovered;
            self.set_pressed(user, hovered);
            let was = self.focused(user);
            let focused = at.and_then(|(x, y)| self.focus_at(user, x, y));
            let outcome = match focused {
                Some(n) if focused != was => KeyOutcome::Focused(n),
                _ => KeyOutcome::Ignored,
            };
            return Response {
                taken: focused.is_some() || hovered.is_some_and(|n| !self.fills_page(n)),
                outcome,
                ..Response::IGNORED
            };
        }
        let target = u.press_target.take();
        self.set_pressed(user, None);
        // A click: let go over what it went down on.
        match target.filter(|&n| Some(n) == hovered) {
            Some(n) => {
                let outcome = self.activate(user, n);
                Response {
                    taken: outcome != KeyOutcome::Ignored || !self.fills_page(n),
                    outcome,
                    ..Response::IGNORED
                }
            }
            None => Response::IGNORED,
        }
    }

    /// What a touch landing on `node` may do: its `touch-action`, narrowed by its ancestors' up to the nearest
    /// scroll container.
    fn touch_action_of(&self, node: Option<NodeId>) -> TouchAction {
        let Some((frame, _)) = self.current.as_ref() else {
            return TouchAction::AUTO;
        };
        let mut allowed = TouchAction::AUTO;
        let mut at = node;
        while let Some(n) = at {
            if let Some(s) = frame.styles.get(n) {
                allowed = allowed.and(s.touch_action);
            }
            if self.scroll_range(n).is_some() {
                break;
            }
            at = self.tree.node(n).parent();
        }
        allowed
    }

    /// What a touch at a point may do: see [`Document::touch_action_of`].
    pub(super) fn touch_action_at(&self, x: f32, y: f32) -> TouchAction {
        self.touch_action_of(self.hit_test(x, y))
    }

    /// Glides the flings on by `dt` seconds, slowing; each stops when it's slow or its scroll container can go
    /// no further.
    pub(super) fn advance_flings(&mut self, dt: f32) {
        let decay = (-dt / FLING_TAU).exp();
        let mut k = 0;
        while k < self.input.pointers.flings.len() {
            let f = self.input.pointers.flings[k];
            let gone = FLING_TAU * (1.0 - decay);
            let delta = (f.v.0 * gone, f.v.1 * gone);
            let rest = match f.scroller {
                Some(n) => self.scroll_taking(n, delta),
                None => {
                    let page = &mut self.input.pointers.unscrolled;
                    page.0 += delta.0;
                    page.1 += delta.1;
                    (0.0, 0.0)
                }
            };
            let v = (f.v.0 * decay, f.v.1 * decay);
            if rest != (0.0, 0.0) || v.0.hypot(v.1) < FLING_STOP {
                self.input.pointers.flings.remove(k);
            } else {
                self.input.pointers.flings[k].v = v;
                k += 1;
            }
        }
    }

    /// `user`'s pointer's last state, as the host sent it: where it is, how hard it presses, how it's tilted.
    /// For a drawing surface, or anything else that wants more than hover and clicks.
    pub fn pointer(&self, user: User) -> Option<Pointer> {
        self.input.pointers.latest[user.index()]
    }

    /// Every pointer of `user`'s the document knows of (hovering, or pressed: each touch that's down), with
    /// whether it's pressed.
    pub fn pointers(&self, user: User) -> impl Iterator<Item = (Pointer, bool)> + '_ {
        self.input
            .pointers
            .tracks
            .iter()
            .filter(move |t| t.user == user)
            .map(|t| (t.pointer, t.down))
    }
}
