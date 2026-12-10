//! The event log: what input did to the page's elements, and where its keyframe animations got to, read once a
//! frame instead of acting on each [`SprigResponse`](crate::document::SprigResponse) as it comes.
//!
//! It's off until [`sprig_document_set_event_log`] turns it on. Each input adds what it did; read the events
//! between the input and the next `sprig_document_update`, which starts the next frame's list. Animation events
//! are the last update's, until the next.

use std::ffi::c_char;

use sprig::{AnimationEventKind, EventKind};

use crate::document::{SprigDocument, SprigNode, handle_of};
use crate::ffi::{Fail, SprigStatus, keep, put, with, with_status};

/// A button or link was activated, by a click, a key or a gamepad.
pub const SPRIG_EVENT_ACTIVATED: u32 = 0;
/// A text field's value changed.
pub const SPRIG_EVENT_EDITED: u32 = 1;
/// Enter in a text field.
pub const SPRIG_EVENT_SUBMITTED: u32 = 2;
/// The user's focus moved to the element.
pub const SPRIG_EVENT_FOCUSED: u32 = 3;
/// The user's primary button (or a touch) went down on the element, at `x`, `y`.
pub const SPRIG_EVENT_PRESS: u32 = 4;
/// The pointer moved to `x`, `y` with the button still down on what it pressed.
pub const SPRIG_EVENT_DRAG: u32 = 5;
/// The press ended: let go, cancelled, or taken over by a scroll or a gesture. Whether it was a click is
/// [`SPRIG_EVENT_ACTIVATED`]'s to say.
pub const SPRIG_EVENT_RELEASE: u32 = 6;
/// The element, `draggable`, started being dragged.
pub const SPRIG_EVENT_DRAG_START: u32 = 7;
/// A drag came over this drop target, which takes it.
pub const SPRIG_EVENT_DRAG_ENTER: u32 = 8;
/// A drag left this drop target, or ended without landing on it.
pub const SPRIG_EVENT_DRAG_LEAVE: u32 = 9;
/// A drag was dropped on this drop target, at `x`, `y`: `sprig_document_dropped_item` has what it carried.
pub const SPRIG_EVENT_DROP: u32 = 10;
/// The element's drag ended: `dropped` says whether on a target that took it.
pub const SPRIG_EVENT_DRAG_END: u32 = 11;
/// Something newer than this header knows.
pub const SPRIG_EVENT_OTHER: u32 = 255;

/// Something one user's input did to an element.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigEvent {
    /// The element. For a press, a drag and a release, the deepest element under the pointer when it went down;
    /// look up from it for what matters. It may have been removed since, and then names nothing.
    pub node: SprigNode,
    /// What happened: [`SPRIG_EVENT_ACTIVATED`] and the rest.
    pub kind: u32,
    /// Whose input it was, from 1, as `sprig_document_set_input_user` numbers them.
    pub user: u32,
    /// For [`SPRIG_EVENT_PRESS`], [`SPRIG_EVENT_DRAG`] and [`SPRIG_EVENT_DROP`], where, in target pixels.
    pub x: f32,
    pub y: f32,
    /// For [`SPRIG_EVENT_DRAG_END`], 1 when it was dropped on a target that took it.
    pub dropped: u32,
}

/// A keyframe animation started (its delay over).
pub const SPRIG_ANIMATION_START: u32 = 0;
/// Another of its iterations began.
pub const SPRIG_ANIMATION_ITERATION: u32 = 1;
/// It played to its end.
pub const SPRIG_ANIMATION_END: u32 = 2;
/// It stopped before its end: the element's style no longer names it.
pub const SPRIG_ANIMATION_CANCEL: u32 = 3;
/// Something newer than this header knows.
pub const SPRIG_ANIMATION_OTHER: u32 = 255;

/// Where a keyframe animation got to, as CSS's `animationstart`, `animationiteration`, `animationend` and
/// `animationcancel`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigAnimationEvent {
    /// The element it animates.
    pub node: SprigNode,
    /// What happened: [`SPRIG_ANIMATION_START`] and the rest.
    pub kind: u32,
    /// Seconds of it played then, not counting its delay (CSS's `elapsedTime`).
    pub elapsed: f32,
    /// Its `@keyframes` rule's name, `name_len` bytes followed by a NUL byte: valid until the next call on the
    /// document.
    pub name: *const c_char,
    pub name_len: usize,
}

const _: () = assert!(size_of::<SprigEvent>() == 32);
const _: () = assert!(size_of::<SprigAnimationEvent>() == 32);

/// Turns the event log on or off. Turning it off drops what's logged.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_event_log(doc: *mut SprigDocument, on: bool) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with_status(doc, |d| {
            d.doc.set_event_log(on);
            Ok(())
        })
    }
}

/// How many events input logged since the last update.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_event_count(doc: *mut SprigDocument) -> usize {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe { with(doc, 0, |d| Ok(d.doc.events().len())) }
}

/// Writes event `index` (oldest first) of those logged since the last update to `out`. False when there's no
/// such event.
///
/// # Safety
///
/// `doc` is null or a live document; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_event(doc: *mut SprigDocument, index: usize, out: *mut SprigEvent) -> bool {
    // SAFETY: the caller promises `doc` is null or live, and `out` null or writable.
    unsafe {
        with(doc, false, |d| {
            let out = out.as_mut().ok_or_else(|| Fail::null("out"))?;
            let Some(e) = d.doc.events().get(index) else {
                return Ok(false);
            };
            let s = d.scale;
            let mut ev = SprigEvent {
                node: handle_of(e.node),
                user: e.user.number().into(),
                ..SprigEvent::default()
            };
            ev.kind = match e.kind {
                EventKind::Activated => SPRIG_EVENT_ACTIVATED,
                EventKind::Edited => SPRIG_EVENT_EDITED,
                EventKind::Submitted => SPRIG_EVENT_SUBMITTED,
                EventKind::Focused => SPRIG_EVENT_FOCUSED,
                EventKind::Press { x, y } => {
                    (ev.x, ev.y) = (x * s, y * s);
                    SPRIG_EVENT_PRESS
                }
                EventKind::Drag { x, y } => {
                    (ev.x, ev.y) = (x * s, y * s);
                    SPRIG_EVENT_DRAG
                }
                EventKind::Release => SPRIG_EVENT_RELEASE,
                EventKind::DragStart => SPRIG_EVENT_DRAG_START,
                EventKind::DragEnter => SPRIG_EVENT_DRAG_ENTER,
                EventKind::DragLeave => SPRIG_EVENT_DRAG_LEAVE,
                EventKind::Drop { x, y } => {
                    (ev.x, ev.y) = (x * s, y * s);
                    SPRIG_EVENT_DROP
                }
                EventKind::DragEnd { dropped } => {
                    ev.dropped = dropped.into();
                    SPRIG_EVENT_DRAG_END
                }
                _ => SPRIG_EVENT_OTHER,
            };
            *out = ev;
            Ok(true)
        })
    }
}

/// Writes how far across and down an element's border box the target pixel `x`, `y` is (a press's or a drag's) to
/// `across` and `down`, each from 0 to 1 and held there when it's outside: through the transforms and the scrolls
/// it's drawn under, as hit testing goes, so it's where the pointer is on what's seen. A slider's value or a color
/// square's saturation is read from it, with no pixels to get wrong. Fails with
/// [`SPRIG_ERROR_RANGE`](crate::ffi::SPRIG_ERROR_RANGE) when the element isn't drawn.
///
/// # Safety
///
/// `doc` is null or a live document; `across` and `down` are each null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_fraction_in(
    doc: *mut SprigDocument,
    node: SprigNode,
    x: f32,
    y: f32,
    across: *mut f32,
    down: *mut f32,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and `across` and `down` null or writable.
    unsafe {
        with_status(doc, |d| {
            let n = d.node(node)?;
            let s = d.scale;
            let (a, b) = d
                .doc
                .fraction_in(n, x / s, y / s)
                .ok_or_else(|| Fail::range(format!("node {node} isn't drawn")))?;
            put(across, a);
            put(down, b);
            Ok(())
        })
    }
}

/// How many animation events the last update reported.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_animation_event_count(doc: *mut SprigDocument) -> usize {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe { with(doc, 0, |d| Ok(d.doc.animation_events().len())) }
}

/// Writes animation event `index` (oldest first) of the last update's to `out`; its name is valid until the next
/// call on the document. False when there's no such event.
///
/// # Safety
///
/// `doc` is null or a live document; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_animation_event(
    doc: *mut SprigDocument,
    index: usize,
    out: *mut SprigAnimationEvent,
) -> bool {
    // SAFETY: the caller promises `doc` is null or live, and `out` null or writable.
    unsafe {
        with(doc, false, |d| {
            let out = out.as_mut().ok_or_else(|| Fail::null("out"))?;
            let SprigDocument { doc, out: buffer, .. } = d;
            let Some(e) = doc.animation_events().get(index) else {
                return Ok(false);
            };
            let name = keep(buffer, &e.name);
            *out = SprigAnimationEvent {
                node: handle_of(e.node),
                kind: match e.kind {
                    AnimationEventKind::Start => SPRIG_ANIMATION_START,
                    AnimationEventKind::Iteration => SPRIG_ANIMATION_ITERATION,
                    AnimationEventKind::End => SPRIG_ANIMATION_END,
                    AnimationEventKind::Cancel => SPRIG_ANIMATION_CANCEL,
                    _ => SPRIG_ANIMATION_OTHER,
                },
                elapsed: e.elapsed,
                name: name.ptr,
                name_len: name.len,
            };
            Ok(true)
        })
    }
}
