//! Input: the pointer, the wheel, keys, text and gamepads, sent to a document as they come, each answered with
//! a [`SprigResponse`] that says what it did.
//!
//! Positions are in target pixels, as given to [`sprig_document_update`](crate::document::sprig_document_update).

use std::ffi::c_char;

use sprig::{Button, Input, KeyEvent, Modifiers, PadAxis, PadButton, Pointer, PointerKind, User};

use crate::document::{FAILED, SprigDocument, SprigResponse};
use crate::ffi::{Fail, SprigStatus, utf8, with, with_status};

/// A pointer's button: the main one (the left mouse button, a touch, a pen's tip).
pub const SPRIG_BUTTON_PRIMARY: u32 = 0;
/// The right mouse button, a pen's barrel button.
pub const SPRIG_BUTTON_SECONDARY: u32 = 1;
/// The wheel's button.
pub const SPRIG_BUTTON_MIDDLE: u32 = 2;
/// A mouse's back button.
pub const SPRIG_BUTTON_BACK: u32 = 3;
/// A mouse's forward button.
pub const SPRIG_BUTTON_FORWARD: u32 = 4;

/// What a pointer is: the mouse (id 0).
pub const SPRIG_POINTER_MOUSE: u32 = 0;
/// A finger on a touch screen.
pub const SPRIG_POINTER_TOUCH: u32 = 1;
/// A pen's tip.
pub const SPRIG_POINTER_PEN: u32 = 2;
/// A pen's eraser end.
pub const SPRIG_POINTER_ERASER: u32 = 3;
/// Something else that points.
pub const SPRIG_POINTER_OTHER: u32 = 4;

/// What happened to a pointer: it moved.
pub const SPRIG_PHASE_MOVE: u32 = 0;
/// Its button went down.
pub const SPRIG_PHASE_DOWN: u32 = 1;
/// Its button came up.
pub const SPRIG_PHASE_UP: u32 = 2;
/// It left the page.
pub const SPRIG_PHASE_LEAVE: u32 = 3;
/// The system took it away mid-press: nothing it pressed is clicked.
pub const SPRIG_PHASE_CANCEL: u32 = 4;

/// A key's modifier: Shift.
pub const SPRIG_MOD_SHIFT: u32 = 1;
/// Control.
pub const SPRIG_MOD_CTRL: u32 = 2;
/// Alt (Option on a Mac).
pub const SPRIG_MOD_ALT: u32 = 4;
/// The Windows key, or Command on a Mac.
pub const SPRIG_MOD_META: u32 = 8;
/// AltGr, which types a layout's third character.
pub const SPRIG_MOD_ALT_GRAPH: u32 = 16;

/// A pointer event of any kind, for [`sprig_document_pointer_event`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigPointerEvent {
    /// [`SPRIG_PHASE_MOVE`] and the rest.
    pub phase: u32,
    /// [`SPRIG_POINTER_MOUSE`] and the rest.
    pub kind: u32,
    /// For [`SPRIG_PHASE_DOWN`] and [`SPRIG_PHASE_UP`], [`SPRIG_BUTTON_PRIMARY`] and the rest.
    pub button: u32,
    /// The host's id for it, unique among its kind's pointers that are down at once (0 for the mouse).
    pub id: u64,
    /// Where it is, in target pixels.
    pub x: f32,
    pub y: f32,
    /// How hard it presses, from 0 to 1.
    pub pressure: f32,
    /// When it happened, in seconds on the host's clock; negative when the host doesn't say, and the document's
    /// clock stands in.
    pub time: f64,
}

fn button_of(b: u32) -> Result<Button, Fail> {
    Ok(match b {
        SPRIG_BUTTON_PRIMARY => Button::Primary,
        SPRIG_BUTTON_SECONDARY => Button::Secondary,
        SPRIG_BUTTON_MIDDLE => Button::Middle,
        SPRIG_BUTTON_BACK => Button::Back,
        SPRIG_BUTTON_FORWARD => Button::Forward,
        _ => return Err(Fail::range(format!("{b} isn't a button"))),
    })
}

fn pointer_kind_of(k: u32) -> Result<PointerKind, Fail> {
    Ok(match k {
        SPRIG_POINTER_MOUSE => PointerKind::Mouse,
        SPRIG_POINTER_TOUCH => PointerKind::Touch,
        SPRIG_POINTER_PEN => PointerKind::Pen,
        SPRIG_POINTER_ERASER => PointerKind::Eraser,
        SPRIG_POINTER_OTHER => PointerKind::Other,
        _ => return Err(Fail::range(format!("{k} isn't a pointer kind"))),
    })
}

/// Sets who the input sent from now on comes from: user 1 (the default) to 8, each with their own pointer, focus
/// and hover (`:hover-by(n)` in CSS).
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_input_user(doc: *mut SprigDocument, user: u32) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with_status(doc, |d| {
            d.user = u8::try_from(user)
                .ok()
                .and_then(User::new)
                .ok_or_else(|| Fail::range(format!("user {user} isn't from 1 to 8")))?;
            Ok(())
        })
    }
}

/// The mouse moved to (`x`, `y`), in target pixels.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_pointer_move(doc: *mut SprigDocument, x: f32, y: f32) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, FAILED, |d| {
            let (x, y) = d.css(x, y);
            Ok(d.send(Input::PointerMove(Pointer::mouse(x, y))))
        })
    }
}

/// A mouse button ([`SPRIG_BUTTON_PRIMARY`] and the rest) went down at (`x`, `y`), in target pixels.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_pointer_down(
    doc: *mut SprigDocument,
    x: f32,
    y: f32,
    button: u32,
) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, FAILED, |d| {
            let (x, y) = d.css(x, y);
            let pointer = Pointer::mouse(x, y).with_pressure(0.5);
            Ok(d.send(Input::PointerDown {
                pointer,
                button: button_of(button)?,
            }))
        })
    }
}

/// A mouse button came up at (`x`, `y`), in target pixels.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_pointer_up(
    doc: *mut SprigDocument,
    x: f32,
    y: f32,
    button: u32,
) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, FAILED, |d| {
            let (x, y) = d.css(x, y);
            Ok(d.send(Input::PointerUp {
                pointer: Pointer::mouse(x, y),
                button: button_of(button)?,
            }))
        })
    }
}

/// The mouse left the page (out of the window).
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_pointer_leave(doc: *mut SprigDocument) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, FAILED, |d| {
            Ok(d.send(Input::PointerLeave(Pointer::mouse(0.0, 0.0))))
        })
    }
}

/// A pointer event of any kind: a touch, a pen, a mouse with more to say.
///
/// # Safety
///
/// `doc` is null or a live document; `event` is null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_pointer_event(
    doc: *mut SprigDocument,
    event: *const SprigPointerEvent,
) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live, and `event` null or readable; `as_ref` turns null into
    // `None`.
    unsafe {
        with(doc, FAILED, |d| {
            let e = *event.as_ref().ok_or_else(|| Fail::null("event"))?;
            let (x, y) = d.css(e.x, e.y);
            let mut pointer = Pointer::new(pointer_kind_of(e.kind)?, e.id, x, y).with_pressure(e.pressure);
            if e.time >= 0.0 {
                pointer = pointer.at_time(e.time);
            }
            let input = match e.phase {
                SPRIG_PHASE_MOVE => Input::PointerMove(pointer),
                SPRIG_PHASE_DOWN => Input::PointerDown {
                    pointer,
                    button: button_of(e.button)?,
                },
                SPRIG_PHASE_UP => Input::PointerUp {
                    pointer,
                    button: button_of(e.button)?,
                },
                SPRIG_PHASE_LEAVE => Input::PointerLeave(pointer),
                SPRIG_PHASE_CANCEL => Input::PointerCancel(pointer),
                p => return Err(Fail::range(format!("{p} isn't a pointer phase"))),
            };
            Ok(d.send(input))
        })
    }
}

/// A wheel or touchpad scrolled by `dx`, `dy` CSS pixels at the mouse: positive `dy` scrolls down (the content
/// moves up), as a browser's wheel event's `deltaY` does.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_wheel(doc: *mut SprigDocument, dx: f32, dy: f32) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe { with(doc, FAILED, |d| Ok(d.send(Input::Wheel { dx, dy }))) }
}

/// CSS pixels a wheel's line scrolls, as [`sprig_document_wheel_lines`] takes them: what sprig-host's window and
/// browsers scroll for a notch of a mouse wheel.
pub const SPRIG_WHEEL_LINE: f32 = 40.0;
const _: () = assert!(SPRIG_WHEEL_LINE == sprig::WHEEL_LINE);

/// A wheel scrolled by `dx`, `dy` lines (notches) at the mouse, [`SPRIG_WHEEL_LINE`] CSS pixels each: positive
/// `dy` scrolls down, as [`sprig_document_wheel`]'s does. A system that counts a notch up as positive (GLFW, SDL,
/// Win32's `WHEEL_DELTA` units divided by 120) sends its negation.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_wheel_lines(doc: *mut SprigDocument, dx: f32, dy: f32) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe { sprig_document_wheel(doc, dx * SPRIG_WHEEL_LINE, dy * SPRIG_WHEEL_LINE) }
}

/// A key went down or up. `key` is what it means on the user's layout, as the UI Events spec names it (`"a"`,
/// `"Enter"`, `"ArrowLeft"`); `code` is which key it is whatever the layout (`"KeyA"`), or empty. `mods` is
/// [`SPRIG_MOD_SHIFT`] and the rest, or'd. Send what it types after it, with [`sprig_document_text`].
///
/// # Safety
///
/// `doc` is null or a live document; `key` and `code` point to as many readable bytes as their lengths say.
#[allow(
    clippy::too_many_arguments,
    reason = "a C function takes each part of a key event on its own"
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_key(
    doc: *mut SprigDocument,
    key: *const c_char,
    key_len: usize,
    code: *const c_char,
    code_len: usize,
    down: bool,
    repeat: bool,
    mods: u32,
) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live, and the strings readable.
    unsafe {
        with(doc, FAILED, |d| {
            let key = utf8(key, key_len, "key")?;
            let code = utf8(code, code_len, "code")?;
            let m = Modifiers::new(
                mods & SPRIG_MOD_SHIFT != 0,
                mods & SPRIG_MOD_CTRL != 0,
                mods & SPRIG_MOD_ALT != 0,
                mods & SPRIG_MOD_META != 0,
            )
            .with_alt_graph(mods & SPRIG_MOD_ALT_GRAPH != 0);
            let event = if down {
                KeyEvent::down(key, code)
            } else {
                KeyEvent::up(key, code)
            };
            Ok(d.send(Input::Key(event.with_mods(m).repeated(repeat))))
        })
    }
}

/// Text typed into the field the user is editing: what a key typed, a paste, or what an input method committed.
///
/// # Safety
///
/// `doc` is null or a live document; `text` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_text(
    doc: *mut SprigDocument,
    text: *const c_char,
    len: usize,
) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live, and the string readable.
    unsafe {
        with(doc, FAILED, |d| {
            let t = utf8(text, len, "text")?;
            Ok(d.send(Input::Text(t)))
        })
    }
}

/// The host lost the user's input (its window lost the focus): what they pressed is let go unclicked.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_blur(doc: *mut SprigDocument) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe { with(doc, FAILED, |d| Ok(d.send(Input::Blur))) }
}

/// A gamepad's button went down or up, by its index on the standard layout (0 is the bottom face button).
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_pad_button(doc: *mut SprigDocument, index: u32, down: bool) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, FAILED, |d| {
            let button = PadButton::standard(index as usize)
                .ok_or_else(|| Fail::range(format!("{index} isn't a standard gamepad button")))?;
            Ok(d.send(Input::Pad { button, down }))
        })
    }
}

/// A gamepad's stick moved, by its axis' index on the standard layout (0 left x, 1 left y, 2 right x, 3 right y),
/// to `value` from -1 to 1.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_pad_axis(doc: *mut SprigDocument, index: u32, value: f32) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, FAILED, |d| {
            let axis = PadAxis::standard(index as usize)
                .ok_or_else(|| Fail::range(format!("{index} isn't a standard gamepad axis")))?;
            Ok(d.send(Input::Axis { axis, value }))
        })
    }
}
