//! Input from any host, in one form: a window system, a browser, or a game engine maps its own events to
//! [`Input`]s and hands them to [`Document::input`], one user at a time, and the [`Response`] says whether the
//! page took each one (what it didn't, the host passes on, to its game say) and what it did that's the host's
//! to act on. Positions are the page's CSS pixels: the host takes away its own offset and scale (and its own
//! scroll of the page, when it scrolls the page itself).
//!
//! - Pointers: a mouse, touches, a pen and its eraser, each with an id and what the device knows (pressure,
//!   tilt, twist, contact size). A mouse or pen hovers, presses and clicks; a touch taps, drags to scroll (and
//!   flings), and two touches pan and pinch. `touch-action` keeps a drag for the page instead, as a game's
//!   on-screen stick wants. [`Document::pointer`] has the last state, for drawing.
//! - Keys, as a browser names them ([`KeyEvent`]): the layout's `key` and the physical `code`, so shortcuts
//!   work on any layout (Ctrl+C on a Cyrillic one too), AltGr types rather than shortcuts, and dead keys and
//!   an input method's keys wait for their text. Hosts that have their own idea of keys send [`Input::Nav`].
//! - Text: [`Input::Text`] for what keys type, a paste, or an input method's commit; [`Input::Compose`] for
//!   an input method's composition, shown in the field until it's committed.
//! - Gamepads: buttons and sticks of the standard layout, navigating the focus (with repeat while held),
//!   activating, going back, and scrolling with the right stick.
//! - Gestures a host recognizes itself (a touchpad's pinch, rotate and two-finger pan).
//!
//! Typing comes in three ways, chosen per user with [`Document::set_keyboard_mode`]:
//! - a keyboard the host has: keys come in as [`Input::Key`] and what they type as [`Input::Text`]. While a
//!   user edits a field, [`Document::text_input`] says where it is, where the caret is, and what it takes, for
//!   the host to show its system keyboard there, place an input method's candidates, or bring up the field a
//!   browser types into;
//! - a text prompt of the system's own, as a console has: the host shows it while [`Document::text_input`] is
//!   `Some`, with the field's value, and puts what was typed back with [`Document::commit_text`];
//! - Sprig's own on-screen keyboard ([`crate::KeyboardMode::OnScreen`]), driven by the same pointer, keys and
//!   gamepad, which needs nothing of the host.
//!
//! What goes on while nothing comes in (a held direction's repeat, a fling, the right stick's scroll) moves
//! with [`Document::set_time`], and [`Document::is_animating`] is true meanwhile.

mod adjust;
mod context;
mod keys;
mod pad;
mod pointer;
#[cfg(test)]
mod tests;

use sprig_dom::USERS;
use sprig_layout::Rect;

use crate::focus::{FocusFrom, Key, KeyOutcome, User};
use crate::{Document, KeyboardMode, NodeId};

/// A pointer's button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Button {
    /// The main button: the left mouse button, a touch, a pen's tip.
    Primary,
    /// The right mouse button, a pen's barrel button.
    Secondary,
    /// The wheel's button.
    Middle,
    /// A mouse's back and forward buttons.
    Back,
    Forward,
}

/// What a pointer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PointerKind {
    Mouse,
    /// A finger on a touch screen.
    Touch,
    /// A pen's tip, hovering over a tablet or touching it.
    Pen,
    /// A pen's eraser end.
    Eraser,
    /// Something else that points.
    Other,
}

impl PointerKind {
    /// Pointers of a kind that share ids: a pen and its eraser are one.
    fn family(self) -> u8 {
        match self {
            PointerKind::Mouse => 0,
            PointerKind::Touch => 1,
            PointerKind::Pen | PointerKind::Eraser => 2,
            PointerKind::Other => 3,
        }
    }
}

/// A pointer's state as an event has it. Made with [`Pointer::mouse`], [`Pointer::touch`], [`Pointer::pen`]
/// or [`Pointer::new`], with what the device knows added.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Pointer {
    /// The host's id for it, unique among its kind's pointers that are down at once (a touch's id; 0 for the
    /// mouse).
    pub id: u64,
    pub kind: PointerKind,
    /// Where it is on the page.
    pub x: f32,
    pub y: f32,
    /// How hard it presses, from 0 to 1; a mouse presses 0.5 while a button is down, as a browser has it.
    pub pressure: f32,
    /// A pen's tilt from upright, in degrees: toward the right (`x`) and toward the user (`y`).
    pub tilt: (f32, f32),
    /// A pen's turn about its own axis, in degrees.
    pub twist: f32,
    /// A touch's contact size, in CSS pixels.
    pub size: (f32, f32),
    /// When the event happened, in seconds on the host's clock; `NaN` when it doesn't say, and the document's
    /// clock ([`Document::set_time`]) stands in. It times double clicks and a fling's speed.
    pub time: f64,
}

impl Pointer {
    /// A pointer of `kind` with id `id` at `(x, y)`, knowing nothing more.
    pub fn new(kind: PointerKind, id: u64, x: f32, y: f32) -> Pointer {
        Pointer {
            id,
            kind,
            x,
            y,
            pressure: 0.0,
            tilt: (0.0, 0.0),
            twist: 0.0,
            size: (1.0, 1.0),
            time: f64::NAN,
        }
    }

    /// The mouse, at `(x, y)`.
    pub fn mouse(x: f32, y: f32) -> Pointer {
        Pointer::new(PointerKind::Mouse, 0, x, y)
    }

    /// Touch `id` at `(x, y)`.
    pub fn touch(id: u64, x: f32, y: f32) -> Pointer {
        Pointer {
            pressure: 0.5,
            ..Pointer::new(PointerKind::Touch, id, x, y)
        }
    }

    /// The pen at `(x, y)`, pressing as hard as `pressure`.
    pub fn pen(x: f32, y: f32, pressure: f32) -> Pointer {
        Pointer {
            pressure,
            ..Pointer::new(PointerKind::Pen, 0, x, y)
        }
    }

    pub fn with_pressure(self, pressure: f32) -> Pointer {
        Pointer { pressure, ..self }
    }

    pub fn with_tilt(self, x: f32, y: f32) -> Pointer {
        Pointer { tilt: (x, y), ..self }
    }

    pub fn with_twist(self, twist: f32) -> Pointer {
        Pointer { twist, ..self }
    }

    pub fn with_size(self, width: f32, height: f32) -> Pointer {
        Pointer {
            size: (width, height),
            ..self
        }
    }

    /// At `seconds` on the host's clock.
    pub fn at_time(self, seconds: f64) -> Pointer {
        Pointer { time: seconds, ..self }
    }

    /// Whether this is the same pointer as `other`: the same id among the same kind.
    fn same(&self, other: &Pointer) -> bool {
        self.id == other.id && self.kind.family() == other.kind.family()
    }
}

/// The modifier keys held with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// The Windows key, or Command on a Mac.
    pub meta: bool,
    /// AltGr, which types a layout's third character; a host that can't tell it from Ctrl+Alt leaves it off,
    /// and Ctrl+Alt counts as AltGr.
    pub alt_graph: bool,
}

impl Modifiers {
    pub const NONE: Modifiers = Modifiers {
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
        alt_graph: false,
    };

    pub fn new(shift: bool, ctrl: bool, alt: bool, meta: bool) -> Modifiers {
        Modifiers {
            shift,
            ctrl,
            alt,
            meta,
            alt_graph: false,
        }
    }

    pub fn with_alt_graph(self, alt_graph: bool) -> Modifiers {
        Modifiers { alt_graph, ..self }
    }

    /// Whether these make a key a shortcut (Ctrl or Command, without Alt or AltGr, which type).
    pub fn shortcut(self) -> bool {
        (self.ctrl || self.meta) && !self.alt && !self.alt_graph
    }
}

/// A key going down or up, as a browser's keyboard event has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct KeyEvent<'a> {
    /// What the key means on the user's layout, as the UI Events spec names it: `"a"`, `"A"`, `"ф"`, `"Enter"`,
    /// `"ArrowLeft"`, `" "`, `"Dead"` (an accent waiting for its letter), `"Process"` (an input method took
    /// it), or `"Unidentified"`.
    pub key: &'a str,
    /// Which key it is on the keyboard, whatever the layout: `"KeyA"`, `"Enter"`, `"Space"`, `"Numpad4"`; empty
    /// when the host can't say.
    pub code: &'a str,
    pub down: bool,
    /// Whether it's the key repeating while held.
    pub repeat: bool,
    pub mods: Modifiers,
}

impl<'a> KeyEvent<'a> {
    /// Key `key` (with `code`) going down.
    pub fn down(key: &'a str, code: &'a str) -> KeyEvent<'a> {
        KeyEvent {
            key,
            code,
            down: true,
            repeat: false,
            mods: Modifiers::NONE,
        }
    }

    /// Key `key` (with `code`) coming up.
    pub fn up(key: &'a str, code: &'a str) -> KeyEvent<'a> {
        KeyEvent {
            down: false,
            ..KeyEvent::down(key, code)
        }
    }

    pub fn with_mods(self, mods: Modifiers) -> KeyEvent<'a> {
        KeyEvent { mods, ..self }
    }

    pub fn repeated(self, repeat: bool) -> KeyEvent<'a> {
        KeyEvent { repeat, ..self }
    }
}

/// A gamepad's button, by where it is on the standard layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PadButton {
    /// The face buttons: bottom (A, Cross), right (B, Circle), left (X, Square) and top (Y, Triangle).
    South,
    East,
    West,
    North,
    LeftBumper,
    RightBumper,
    LeftTrigger,
    RightTrigger,
    /// The smaller middle buttons: Back, View, Share or Select; and Start, Menu or Options.
    Select,
    Start,
    /// The sticks, pressed in.
    LeftStick,
    RightStick,
    /// The d-pad.
    Up,
    Down,
    Left,
    Right,
    /// The logo button.
    Home,
}

impl PadButton {
    /// The button at `index` of the W3C standard gamepad layout, as a browser's `Gamepad.buttons` has them.
    pub fn standard(index: usize) -> Option<PadButton> {
        use PadButton::*;
        const ORDER: [PadButton; 17] = [
            South,
            East,
            West,
            North,
            LeftBumper,
            RightBumper,
            LeftTrigger,
            RightTrigger,
            Select,
            Start,
            LeftStick,
            RightStick,
            Up,
            Down,
            Left,
            Right,
            Home,
        ];
        ORDER.get(index).copied()
    }
}

/// A gamepad's stick axis. Each goes from -1 to 1: right is positive `x`, down is positive `y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PadAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
}

impl PadAxis {
    /// The axis at `index` of the W3C standard gamepad layout, as a browser's `Gamepad.axes` has them.
    pub fn standard(index: usize) -> Option<PadAxis> {
        [PadAxis::LeftX, PadAxis::LeftY, PadAxis::RightX, PadAxis::RightY]
            .get(index)
            .copied()
    }
}

/// A two-finger gesture's change since its last event: how far it panned, how much it scaled and turned,
/// about its center. A touchpad's pinch, rotate and two-finger pan come from the host this way, and two touches
/// on the page make them too.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Gesture {
    /// Its center, on the page.
    pub x: f32,
    pub y: f32,
    /// How far the fingers moved, in CSS pixels: the content follows them, so a pan up scrolls down.
    pub pan: (f32, f32),
    /// The scale it made, as a factor: above 1 spreads the fingers (zooms in).
    pub scale: f32,
    /// How far it turned, in degrees clockwise.
    pub rotation: f32,
}

impl Gesture {
    /// A gesture at `(x, y)` that does nothing yet.
    pub fn at(x: f32, y: f32) -> Gesture {
        Gesture {
            x,
            y,
            pan: (0.0, 0.0),
            scale: 1.0,
            rotation: 0.0,
        }
    }

    pub fn with_pan(self, dx: f32, dy: f32) -> Gesture {
        Gesture { pan: (dx, dy), ..self }
    }

    pub fn with_scale(self, scale: f32) -> Gesture {
        Gesture { scale, ..self }
    }

    pub fn with_rotation(self, degrees: f32) -> Gesture {
        Gesture {
            rotation: degrees,
            ..self
        }
    }

    /// Whether it scales or turns.
    fn transforms(&self) -> bool {
        self.scale != 1.0 || self.rotation != 0.0
    }
}

/// CSS pixels a mouse wheel's line (a notch) scrolls, for a host turning lines into [`Input::Wheel`]'s pixels: what
/// browsers scroll.
pub const WHEEL_LINE: f32 = 40.0;

/// One input event for a user, as [`Document::input`] takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Input<'a> {
    /// A pointer moved (a mouse or pen hovering, or anything dragging).
    PointerMove(Pointer),
    /// A pointer's button went down: a mouse button, a touch's contact, a pen's tip.
    PointerDown { pointer: Pointer, button: Button },
    /// A pointer's button came up.
    PointerUp { pointer: Pointer, button: Button },
    /// A pointer left the page: the mouse out of the window, a pen out of range.
    PointerLeave(Pointer),
    /// The system took a pointer away mid-press (a touch turned into its own gesture): nothing it pressed is
    /// clicked.
    PointerCancel(Pointer),
    /// A wheel or a touchpad scrolled, in CSS pixels: positive `dy` scrolls down (the content moves up), as a
    /// browser's wheel event's `deltaY` does. A host turns lines ([`WHEEL_LINE`]) and pages into pixels, and
    /// Shift+wheel into `dx`, as its platform does.
    Wheel { dx: f32, dy: f32 },
    /// A gesture the host recognized: its pan scrolls like a wheel, and its scale and turn come back in
    /// [`Response::gesture`].
    Gesture(Gesture),
    /// A key went down or up.
    Key(KeyEvent<'a>),
    /// A key that moves the focus or acts on it, for hosts that map keys (or anything else) to actions
    /// themselves.
    Nav { key: Key, down: bool, shift: bool },
    /// Text typed into the field the user is editing: what a key typed (send it after its [`Input::Key`],
    /// whether that was taken or not: a browser's input event, a window system's text event), a paste, or what
    /// an input method committed (which replaces its composition). Control characters are left out.
    Text(&'a str),
    /// An input method's composition: `text` shown in the field at the caret, not yet typed, with its selected
    /// part `cursor` (bytes of `text`; `None`: the caret at its end). Each replaces the last; empty `text` takes
    /// it back.
    Compose {
        text: &'a str,
        cursor: Option<(usize, usize)>,
    },
    /// A gamepad's button went down or up.
    Pad { button: PadButton, down: bool },
    /// A gamepad's stick moved, to `value` from -1 to 1.
    Axis { axis: PadAxis, value: f32 },
    /// The host lost the user's input (its window lost the focus): what they pressed is let go unclicked, held
    /// directions stop, and a composition is taken back.
    Blur,
    /// The system's drag came over the page at (`x`, `y`), carrying `data`: what it knows of it then (a browser
    /// tells files' types, not their names, until the drop). [`Response`]'s `taken` says whether a drop target
    /// there takes it, for the host's cursor. See [`crate::Drag`].
    DragEnter { data: &'a crate::DragData, x: f32, y: f32 },
    /// The system's drag moved over the page.
    DragOver { x: f32, y: f32 },
    /// The system's drag left the page, or was called off.
    DragLeave,
    /// The system's drag was dropped at (`x`, `y`), with all it carries when the host has more now than it had
    /// at [`Input::DragEnter`] (a browser's file names). A drop with no enter before it is taken as both.
    /// [`Response::outcome`] is [`KeyOutcome::Dropped`] when a target took it.
    Drop {
        data: Option<&'a crate::DragData>,
        x: f32,
        y: f32,
    },
}

/// What an [`Input`] did.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Response {
    /// Whether the page took it: the pointer is over one of its elements (not the root element or the body,
    /// which only fill the page), a button went down on one, a key or text did something. A host that shares
    /// input with a game passes on what wasn't taken.
    pub taken: bool,
    /// What it did that's the host's to act on: a button or link activated, a field edited or submitted, the
    /// focus moved, text copied.
    pub outcome: KeyOutcome,
    /// Of a scroll (a wheel, a touch's drag, a gesture's pan), what no scroll container on the page took: the
    /// host scrolls its view of the page by it, or passes it on.
    pub unscrolled: (f32, f32),
    /// A gesture's scale and turn (from the host, or two touches), for the host to zoom or turn by. `taken` says
    /// whether the page kept it: what's under it has a `touch-action` without `pinch-zoom`.
    pub gesture: Option<Gesture>,
}

impl Response {
    pub(crate) const IGNORED: Response = Response {
        taken: false,
        outcome: KeyOutcome::Ignored,
        unscrolled: (0.0, 0.0),
        gesture: None,
    };

    pub(crate) fn taken(outcome: KeyOutcome) -> Response {
        Response {
            taken: true,
            outcome,
            ..Response::IGNORED
        }
    }

    pub(crate) fn over(taken: bool) -> Response {
        Response {
            taken,
            ..Response::IGNORED
        }
    }

    /// A key's outcome (or [`Document::commit_text`]'s): taken unless it's [`KeyOutcome::Ignored`].
    pub fn key(outcome: KeyOutcome) -> Response {
        Response {
            taken: outcome != KeyOutcome::Ignored,
            outcome,
            ..Response::IGNORED
        }
    }
}

/// A user typing into a field on the host's keyboard: see [`Document::text_input`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextInput {
    /// The `input` element: [`Document::value`] has what's in it.
    pub field: NodeId,
    /// Its border box on the page, scrolled where its scroll containers are: what a system keyboard keeps
    /// clear of.
    pub rect: Rect,
    /// The user's caret on the page, as the last update drew it: where an input method's candidates go.
    pub caret: Rect,
    /// What keyboard it wants: see [`Document::input_hints`].
    pub hints: crate::TextInputHints,
}

/// The system's clipboard, as a host reaches it: plugged into a document with [`Document::set_clipboard`], it
/// takes what Ctrl+C and Ctrl+X copy (from a field, or text selected on the page) and gives Ctrl+V its text, so
/// the host has nothing more to do for them. Wrap whatever the platform offers: a clipboard library, a game
/// engine's, an app framework's. Its text is shared by every user.
pub trait Clipboard: Send {
    /// The text on the clipboard; `None` when it holds none (or something else, such as an image).
    fn get_text(&mut self) -> Option<String>;
    /// Puts `text` on the clipboard.
    fn set_text(&mut self, text: &str);
}

/// Every user's input state beyond hover, press and focus.
#[derive(Debug, Default)]
pub(crate) struct InputState {
    pointers: pointer::Pointers,
    pads: [pad::Pad; USERS as usize],
    /// The text last copied or cut: see [`Document::copied`].
    pub(crate) copied: String,
    /// Each user's modifier keys: see [`Document::modifiers`].
    mods: [Modifiers; USERS as usize],
    /// Whether touch adjustment is off: see [`Document::set_touch_adjustment`].
    touch_adjustment_off: bool,
}

impl InputState {
    /// Whether anything moves while no input comes in.
    pub(crate) fn moving(&self) -> bool {
        self.pointers.moving() || self.pads.iter().any(pad::Pad::moving)
    }
}

impl Document {
    /// Takes an input event of `user`'s: see [`Input`] for each. The live frame (from the last
    /// [`Document::update`]) is what's hit; update again to see what changed.
    pub fn input(&mut self, user: User, input: Input<'_>) -> Response {
        self.sync_focus_domain();
        self.track_modifiers(user, &input);
        if matches!(input, Input::PointerDown { .. } | Input::Blur) {
            self.reset_select_search(user);
        }
        if !self.events.enabled() {
            return self.dispatch(user, input);
        }
        let pressed = self.users[user.index()].press_target;
        let moved = matches!(input, Input::PointerMove(_));
        // A navigation key going down is the focused element's, logged before what it does.
        let key = match input {
            Input::Key(k) if k.down => keys::action(k.key, k.code, k.mods),
            Input::Nav { key, down: true, shift } => Some((key, shift)),
            _ => None,
        };
        if let Some((key, shift)) = key
            && let Some(node) = self.focused(user)
        {
            let kind = crate::EventKind::Key { key, shift };
            self.emit_event(crate::Event { user, node, kind });
        }
        let r = self.dispatch(user, input);
        let adjusted = self.input.pointers.adjusted.take();
        if let Input::PointerDown {
            pointer,
            button: Button::Secondary,
        } = input
            && let Some(node) = self.hit_test(pointer.x, pointer.y)
        {
            let kind = crate::EventKind::ContextMenu {
                x: pointer.x,
                y: pointer.y,
                keyboard: false,
            };
            self.emit_event(crate::Event { user, node, kind });
        }
        self.log_input(user, pressed, moved, adjusted.map(|a| (a.target, a.from)), &r);
        r
    }

    /// The modifier keys `user` holds, as their keyboard's last key said: for a click that a held Ctrl or Shift
    /// changes (adding to a selection, or extending it). [`Modifiers::NONE`] for a host that sends only
    /// [`Input::Nav`].
    pub fn modifiers(&self, user: User) -> Modifiers {
        self.input.mods[user.index()]
    }

    /// Keeps what [`Document::modifiers`] says: a key's modifiers, with the key itself when it's one of them.
    fn track_modifiers(&mut self, user: User, input: &Input<'_>) {
        let mods = &mut self.input.mods[user.index()];
        match input {
            Input::Key(k) => {
                *mods = k.mods;
                match k.key {
                    "Shift" => mods.shift = k.down,
                    "Control" => mods.ctrl = k.down,
                    "Alt" => mods.alt = k.down,
                    "Meta" | "OS" | "Super" => mods.meta = k.down,
                    "AltGraph" => mods.alt_graph = k.down,
                    _ => {}
                }
            }
            Input::Blur => *mods = Modifiers::NONE,
            _ => {}
        }
    }

    fn dispatch(&mut self, user: User, input: Input<'_>) -> Response {
        // Escape calls off a drag on the page.
        let escape = match input {
            Input::Key(k) => k.down && k.key == "Escape",
            Input::Nav { key, down, .. } => down && key == Key::Escape,
            _ => false,
        };
        if escape && self.drag(user).is_some_and(|d| d.source != crate::DragSource::External) {
            self.cancel_drag(user);
            return Response::taken(KeyOutcome::Ignored);
        }
        if escape && self.cancel_pointer_lists(user) {
            return Response::taken(KeyOutcome::Pressed);
        }
        match input {
            Input::PointerMove(p) => self.pointer_move(user, p),
            Input::PointerDown { pointer, button } => self.pointer_down(user, pointer, button),
            Input::PointerUp { pointer, button } => self.pointer_up(user, pointer, button),
            Input::PointerLeave(p) => self.pointer_gone(user, p, false),
            Input::PointerCancel(p) => self.pointer_gone(user, p, true),
            Input::Wheel { dx, dy } => {
                let at = self.users[user.index()].pointer;
                let r = self.scroll_at(at, (dx, dy));
                // The content moved under the pointer.
                self.hover_pointer(user);
                r
            }
            Input::Gesture(g) => self.gesture(user, g),
            Input::Key(k) => self.key_event(user, k),
            Input::Nav { key, down, shift } => self.nav(user, key, down, shift),
            Input::Text(text) => match self.committed_text(user, text) {
                KeyOutcome::Ignored => Response::IGNORED,
                out => Response::taken(out),
            },
            Input::Compose { text, cursor } => Response::key(self.compose(user, text, cursor)),
            Input::Pad { button, down } => self.pad_button(user, button, down),
            Input::Axis { axis, value } => self.pad_axis(user, axis, value),
            Input::Blur => {
                self.blur(user);
                self.cancel_drag(user);
                Response::IGNORED
            }
            Input::DragEnter { .. } | Input::DragOver { .. } | Input::DragLeave | Input::Drop { .. } => {
                self.drag_input(user, input)
            }
        }
    }

    /// A navigation key of `user`'s going down or up. Escape that nothing else takes leaves the field being
    /// edited.
    fn nav(&mut self, user: User, key: Key, down: bool, shift: bool) -> Response {
        let outcome = if down {
            self.key_down(user, key, shift)
        } else {
            self.key_up(user, key)
        };
        if outcome != KeyOutcome::Ignored {
            return Response::taken(outcome);
        }
        if down && key == Key::Escape && self.editing(user).is_some() {
            self.focus(user, None, FocusFrom::Keyboard);
            return Response::taken(KeyOutcome::Ignored);
        }
        Response::IGNORED
    }

    /// Scrolls the innermost scroll container at `at` that can move by `delta`, as a wheel there does; the rest
    /// is [`Response::unscrolled`].
    fn scroll_at(&mut self, at: Option<(f32, f32)>, delta: (f32, f32)) -> Response {
        let scroller = at.and_then(|(x, y)| self.scroller_at(x, y, delta));
        let rest = match scroller {
            Some(n) => self.scroll_taking(n, delta),
            None => delta,
        };
        Response {
            taken: rest != delta,
            unscrolled: rest,
            ..Response::IGNORED
        }
    }

    /// Scrolls `node` by `delta` as far as it goes; returns the rest.
    fn scroll_taking(&mut self, node: NodeId, delta: (f32, f32)) -> (f32, f32) {
        let (x0, y0) = self.scroll_offset(node);
        self.scroll_by(node, delta);
        let (x1, y1) = self.scroll_offset(node);
        let rest = |d: f32, moved: f32| if (d - moved).abs() < 0.01 { 0.0 } else { d - moved };
        (rest(delta.0, x1 - x0), rest(delta.1, y1 - y0))
    }

    /// A gesture of `user`'s: its pan scrolls what's under its center; its scale and turn are the host's,
    /// unless what's under it keeps a pinch for the page (`touch-action` without `pinch-zoom`).
    fn gesture(&mut self, _user: User, g: Gesture) -> Response {
        let mut r = Response::IGNORED;
        if g.pan != (0.0, 0.0) {
            r = self.scroll_at(Some((g.x, g.y)), (-g.pan.0, -g.pan.1));
        }
        if g.transforms() {
            let kept = !self.touch_action_at(g.x, g.y).pinch_zoom;
            r.taken |= kept;
            r.gesture = Some(Gesture { pan: (0.0, 0.0), ..g });
        }
        r
    }

    /// `user`'s input is lost: presses let go unclicked, held directions and drags stop, a composition is taken
    /// back.
    fn blur(&mut self, user: User) {
        self.release_pointers(user);
        self.input.pads[user.index()] = pad::Pad::default();
        self.release_space(user);
        self.end_compose(user);
    }

    /// Moves `user`'s `:hover` to what's under their pointer now (and their press, while their button is down).
    fn hover_pointer(&mut self, user: User) -> Response {
        let u = &self.users[user.index()];
        let target = u.pointer.and_then(|(x, y)| self.hit_test(x, y));
        if target != self.hovered(user) {
            self.set_hovered(user, target);
            if self.users[user.index()].button_down {
                self.set_pressed(user, target);
            }
        }
        Response::over(target.is_some_and(|n| !self.fills_page(n)))
    }

    /// Whether `node` is the root element or the body, which fill the page rather than sit on it.
    fn fills_page(&self, node: NodeId) -> bool {
        let tag = self.tree.element(node).map(|e| e.tag);
        tag.is_some() && (tag == self.atoms.get("html") || tag == self.atoms.get("body"))
    }

    /// The field `user` is typing into on the host's keyboard, where it is, where their caret is and what it
    /// keyboard it wants; `None` when they aren't editing one, or type on Sprig's on-screen keyboard. While it's
    /// `Some`, a host shows its system keyboard of the kind the hints say (or a browser's field to type into, or a
    /// console's text prompt; none for [`crate::InputMode::None`]), and turns its input method on unless it's a
    /// password.
    pub fn text_input(&self, user: User) -> Option<TextInput> {
        if self.keyboard_mode(user) != KeyboardMode::Host {
            return None;
        }
        let field = self.editing(user)?;
        let rect = self.drawn_rect(field)?;
        Some(TextInput {
            field,
            rect,
            caret: self
                .caret_rect(user, field)
                .unwrap_or(Rect::new(rect.x, rect.y, 1.0, rect.h)),
            hints: self.input_hints_of(field)?,
        })
    }

    /// Puts `value` in the field `user` is editing, all of it, as a system's text prompt returns it; with
    /// `submit`, then submits the field as Enter would. Returns what it did: [`KeyOutcome::Submitted`],
    /// [`KeyOutcome::Edited`], or [`KeyOutcome::Ignored`] when they aren't editing a field.
    pub fn commit_text(&mut self, user: User, value: &str, submit: bool) -> KeyOutcome {
        let Some(field) = self.editing(user) else {
            return KeyOutcome::Ignored;
        };
        let edited = self.set_value(field, value);
        if submit {
            return self.key_down(user, Key::Enter, false);
        }
        if edited {
            KeyOutcome::Edited(field)
        } else {
            KeyOutcome::Caret(field)
        }
    }

    /// The text last copied or cut, from a field or the page ([`KeyOutcome::Copied`], [`KeyOutcome::Cut`]), for
    /// the host to put on its clipboard when it hasn't plugged one in with [`Document::set_clipboard`].
    pub fn copied(&self) -> &str {
        &self.input.copied
    }

    /// Plugs in the system's clipboard (or takes it out, with `None`). With one, copying and cutting put their
    /// text on it as well as in [`Document::copied`], and pasting types its text into the field being edited: the
    /// outcome is then [`KeyOutcome::Edited`] (or [`KeyOutcome::Caret`] when nothing changed) rather than
    /// [`KeyOutcome::Paste`]. Without one, the host acts on those outcomes itself, as a browser does with its
    /// clipboard events.
    pub fn set_clipboard(&mut self, clipboard: Option<Box<dyn Clipboard>>) {
        self.clipboard = clipboard;
    }

    /// Copies what `user` has selected, in the field they're editing or on the page, as Ctrl+C does: for an app's
    /// Edit menu or a context menu. [`KeyOutcome::Copied`], or [`KeyOutcome::Ignored`] with nothing selected.
    pub fn copy(&mut self, user: User) -> KeyOutcome {
        self.key_down(user, Key::Copy, false)
    }

    /// Cuts what `user` has selected in the field they're editing, as Ctrl+X does. [`KeyOutcome::Cut`], or
    /// [`KeyOutcome::Caret`] with nothing selected; text selected on the page is copied, as it can't be cut.
    pub fn cut(&mut self, user: User) -> KeyOutcome {
        match self.key_down(user, Key::Cut, false) {
            KeyOutcome::Ignored => self.key_down(user, Key::Copy, false),
            out => out,
        }
    }

    fn committed_text(&mut self, user: User, text: &str) -> KeyOutcome {
        if let Some(out) = self.select_text(user, text) {
            return out;
        }
        // Native controls retain ownership even when they decline empty/control-only text.
        if self.editing(user).is_some() {
            return self.paste(user, text);
        }
        if self.select_takes_text(user) || text.is_empty() || text.chars().any(char::is_control) {
            return KeyOutcome::Ignored;
        }
        let Some(node) = self.focused(user).filter(|&n| self.app_keys(n)) else {
            return KeyOutcome::Ignored;
        };
        if self.is_text_field(node) {
            return KeyOutcome::Ignored;
        }
        if self.events.enabled() {
            self.emit_event(crate::Event {
                user,
                node,
                kind: crate::EventKind::Text {
                    text: text.into(),
                    time: self.time(),
                },
            });
        }
        KeyOutcome::Pressed
    }

    /// Types `text` into the field `user` is editing, over their selection, as a paste: for a paste that came
    /// from somewhere else (a browser's paste event, an app's own clipboard). [`KeyOutcome::Edited`],
    /// [`KeyOutcome::Caret`] when nothing changed, or [`KeyOutcome::Ignored`] when they aren't editing a field.
    pub fn paste(&mut self, user: User, text: &str) -> KeyOutcome {
        let Some(field) = self.editing(user) else {
            return KeyOutcome::Ignored;
        };
        self.end_compose(user);
        if self.insert_text(user, text) {
            KeyOutcome::Edited(field)
        } else {
            KeyOutcome::Caret(field)
        }
    }

    /// Selects everything in the field `user` is editing, or else all the text on the page they can select, as
    /// Ctrl+A does.
    pub fn select_all(&mut self, user: User) -> KeyOutcome {
        self.key_down(user, Key::SelectAll, false)
    }

    /// Puts what was just copied on the clipboard, if one is plugged in.
    pub(crate) fn send_copied(&mut self) {
        if let Some(c) = &mut self.clipboard {
            c.set_text(&self.input.copied);
        }
    }

    /// Ctrl+V in `field`, which `user` is editing: the clipboard's text typed in, or with no clipboard plugged
    /// in, [`KeyOutcome::Paste`] for the host.
    pub(crate) fn paste_from_clipboard(&mut self, user: User, field: NodeId) -> KeyOutcome {
        let Some(c) = &mut self.clipboard else {
            return KeyOutcome::Paste(field);
        };
        match c.get_text() {
            Some(text) => self.paste(user, &text),
            None => KeyOutcome::Caret(field),
        }
    }

    /// The pointer `user`'s pointer shows, as CSS names it: the `cursor` of the element under it, with `auto`
    /// as a browser takes it (`text` over a text field, `pointer` over a link, `text` over text they can select,
    /// `default` elsewhere).
    pub fn cursor(&self, user: User) -> &str {
        let Some(node) = self.hovered(user) else {
            return "default";
        };
        let styles = self.current.as_ref().map(|(f, _)| &f.styles);
        let set = styles.and_then(|s| s.get(node)).map(|s| &*s.cursor);
        match set {
            Some(c) if c != "auto" => c,
            _ => {
                let chain = || std::iter::once(node).chain(self.tree.ancestors(node));
                let link = self.atoms.get("a");
                if chain().any(|n| self.is_text_field(n)) {
                    "text"
                } else if chain().any(|n| {
                    self.tree.element(n).is_some_and(|e| Some(e.tag) == link) && self.attr(n, "href").is_some()
                }) {
                    "pointer"
                } else if self.over_selectable_text(user, node) {
                    "text"
                } else {
                    "default"
                }
            }
        }
    }

    /// Moves what goes on while no input comes in by `dt` seconds, to `now`: held directions repeat, flings
    /// glide, the right stick scrolls. Called by [`Document::set_time`].
    pub(crate) fn advance_input(&mut self, now: f64, dt: f64) {
        if !self.input.moving() || dt <= 0.0 {
            return;
        }
        self.advance_pads(now, dt as f32);
        self.advance_flings(dt as f32);
        self.advance_list_drags(dt as f32);
    }

    /// What flings and the right stick scrolled that no scroll container took, since this was last asked: the
    /// host scrolls its view of the page by it.
    pub fn take_unscrolled(&mut self) -> (f32, f32) {
        std::mem::take(&mut self.input.pointers.unscrolled)
    }
}
