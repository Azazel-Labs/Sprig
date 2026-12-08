//! Gamepads on the standard layout. The d-pad and the left stick move the focus (repeating while held: after
//! 0.4 seconds, then every 0.1), South activates (pressing a button while it's held, as Space does), East goes
//! back (closing an on-screen keyboard, leaving a field), the bumpers step through the Tab order, the triggers
//! page, and the right stick scrolls. While a field is edited, West deletes and North types a space, as on a
//! console's keyboard. The rest (Start, Select, Home, the sticks pressed in) are the host's.

use super::{PadAxis, PadButton, Response};
use crate::focus::{Key, KeyOutcome, User};
use crate::{Document, NodeId};

/// How long a held direction waits before it repeats, and then between repeats.
const FIRST_REPEAT: f64 = 0.4;
const REPEAT: f64 = 0.1;
/// How far the left stick goes before it's a direction, and how far back before it's let go.
const STICK_ON: f32 = 0.5;
const STICK_OFF: f32 = 0.3;
/// The right stick's dead zone, and how fast it scrolls at full tilt, in pixels a second.
const DEAD_ZONE: f32 = 0.15;
const SCROLL_SPEED: f32 = 1600.0;

/// One user's gamepad.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pad {
    /// The direction held (by the d-pad or the left stick), and when it next repeats.
    held: Option<(Key, f64)>,
    left: (f32, f32),
    /// The direction the left stick is held in.
    stick: Option<Key>,
    /// The right stick, past its dead zone.
    scroll: (f32, f32),
    /// Whether South pressed a button, to activate as it comes up.
    south: bool,
}

impl Pad {
    pub(super) fn moving(&self) -> bool {
        self.held.is_some() || self.scroll != (0.0, 0.0)
    }
}

/// `v` past the dead zone, from 0 to 1.
fn live(v: f32) -> f32 {
    if v.abs() < DEAD_ZONE {
        0.0
    } else {
        v.signum() * (v.abs() - DEAD_ZONE) / (1.0 - DEAD_ZONE)
    }
}

impl Document {
    pub(super) fn pad_button(&mut self, user: User, button: PadButton, down: bool) -> Response {
        let u = user.index();
        let editing = self.editing(user).is_some();
        let dir = match button {
            PadButton::Up => Some(Key::Up),
            PadButton::Down => Some(Key::Down),
            PadButton::Left => Some(Key::Left),
            PadButton::Right => Some(Key::Right),
            _ => None,
        };
        if let Some(key) = dir {
            let pad = &mut self.input.pads[u];
            if down {
                pad.held = Some((key, self.media.time + FIRST_REPEAT));
                return self.nav(user, key, true, false);
            }
            if pad.held.is_some_and(|(k, _)| k == key) {
                pad.held = None;
            }
            return Response::IGNORED;
        }
        match button {
            PadButton::South if down => {
                if self.focused(user).is_some_and(|n| self.is_button(n)) {
                    self.input.pads[u].south = true;
                    return self.nav(user, Key::Space, true, false);
                }
                self.nav(user, Key::Enter, true, false)
            }
            PadButton::South if std::mem::take(&mut self.input.pads[u].south) => {
                self.nav(user, Key::Space, false, false)
            }
            PadButton::East if down => self.nav(user, Key::Escape, true, false),
            PadButton::West if down && editing => self.nav(user, Key::Backspace, true, false),
            PadButton::North if down && editing => {
                let field = self.editing(user);
                let edited = self.insert_text(user, " ");
                Response::key(match field {
                    Some(f) if edited => KeyOutcome::Edited(f),
                    Some(f) => KeyOutcome::Caret(f),
                    None => KeyOutcome::Ignored,
                })
            }
            PadButton::LeftBumper | PadButton::RightBumper if down => {
                self.nav(user, Key::Tab, true, button == PadButton::LeftBumper)
            }
            PadButton::LeftTrigger if down => self.nav(user, Key::PageUp, true, false),
            PadButton::RightTrigger if down => self.nav(user, Key::PageDown, true, false),
            _ => Response::IGNORED,
        }
    }

    /// Whether `node` is a `button`, which South presses as Space does.
    fn is_button(&self, node: NodeId) -> bool {
        let button = self.atoms.get("button");
        self.tree.element(node).is_some_and(|e| Some(e.tag) == button)
    }

    pub(super) fn pad_axis(&mut self, user: User, axis: PadAxis, value: f32) -> Response {
        let pad = &mut self.input.pads[user.index()];
        let value = if value.is_finite() { value.clamp(-1.0, 1.0) } else { 0.0 };
        match axis {
            PadAxis::LeftX => pad.left.0 = value,
            PadAxis::LeftY => pad.left.1 = value,
            PadAxis::RightX => pad.scroll.0 = live(value),
            PadAxis::RightY => pad.scroll.1 = live(value),
        }
        if matches!(axis, PadAxis::RightX | PadAxis::RightY) {
            return Response::IGNORED;
        }
        let (x, y) = pad.left;
        let far = x.abs().max(y.abs());
        let toward = if x.abs() > y.abs() {
            if x < 0.0 { Key::Left } else { Key::Right }
        } else if y < 0.0 {
            Key::Up
        } else {
            Key::Down
        };
        let dir = if far >= STICK_ON {
            Some(toward)
        } else if far >= STICK_OFF {
            pad.stick
        } else {
            None
        };
        if dir == pad.stick {
            return Response::IGNORED;
        }
        let was = std::mem::replace(&mut pad.stick, dir);
        match dir {
            Some(key) => {
                pad.held = Some((key, self.media.time + FIRST_REPEAT));
                self.nav(user, key, true, false)
            }
            None => {
                if was.is_some() && pad.held.map(|(k, _)| k) == was {
                    pad.held = None;
                }
                Response::IGNORED
            }
        }
    }

    /// Repeats held directions that are due by `now`, and scrolls by the right sticks for `dt` seconds.
    pub(super) fn advance_pads(&mut self, now: f64, dt: f32) {
        for u in 0..self.input.pads.len() {
            let Some(user) = User::new(u as u8 + 1) else { continue };
            let pad = self.input.pads[u];
            if let Some((key, next)) = pad.held
                && now >= next
            {
                self.input.pads[u].held = Some((key, now + REPEAT));
                self.nav(user, key, true, false);
            }
            if pad.scroll != (0.0, 0.0) {
                let speed = |v: f32| v.signum() * v * v * SCROLL_SPEED * dt;
                let delta = (speed(pad.scroll.0), speed(pad.scroll.1));
                let from = self.focused(user).or(self.hovered(user));
                let rest = match self.scroller_from(from, delta) {
                    Some(n) => self.scroll_taking(n, delta),
                    None => delta,
                };
                let page = &mut self.input.pointers.unscrolled;
                page.0 += rest.0;
                page.1 += rest.1;
            }
        }
    }
}
