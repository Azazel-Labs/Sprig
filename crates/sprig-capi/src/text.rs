//! Fonts and typing: font faces added from memory, an input method's composition, the field the user types into
//! (for a system keyboard or a console's text prompt), and the mouse pointer to show.

use std::ffi::c_char;

use sprig::{FaceInfo, FieldKind, Input, Response};

use crate::document::{FAILED, SprigDocument, SprigRect, SprigResponse, handle_of};
use crate::ffi::{Fail, SPRIG_ERROR_FORMAT, SPRIG_NUL, SprigStatus, SprigStr, keep, put, utf8, with, with_status};

/// Adds a font face, `data_len` bytes of a TrueType or OpenType file (copied), for `font-family: <family>`. A
/// static face has weight `weight` (400 is normal, 700 bold); a variable face with a `wght` axis gives its range
/// as `weight` to `max_weight`, and a static one gives 0 for `max_weight`. Fails with [`SPRIG_ERROR_FORMAT`]
/// when the data isn't a font.
///
/// # Safety
///
/// `doc` is null or a live document; `family` points to `family_len` readable bytes; `data` to `data_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_add_font(
    doc: *mut SprigDocument,
    family: *const c_char,
    family_len: usize,
    data: *const u8,
    data_len: usize,
    weight: u16,
    max_weight: u16,
    italic: bool,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and the string and data readable.
    unsafe {
        with_status(doc, |d| {
            let family = utf8(family, family_len, "family")?;
            if data.is_null() {
                return Err(Fail::null("data"));
            }
            let data = std::slice::from_raw_parts(data, data_len).to_vec();
            let info = FaceInfo {
                weight,
                italic,
                variable_weight: (max_weight != 0).then_some((weight, max_weight)),
            };
            if !d.doc.add_font(family, data, info) {
                return Err(Fail::new(
                    SPRIG_ERROR_FORMAT,
                    format!("the data for {family:?} isn't a font"),
                ));
            }
            Ok(())
        })
    }
}

/// Whether font families are also looked for among the fonts installed on the machine, with the platform's
/// fallback fonts for characters the chosen font lacks. Off by default, so every machine draws a page the same.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_system_fonts(doc: *mut SprigDocument, on: bool) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with_status(doc, |d| {
            d.doc.set_system_fonts(on);
            Ok(())
        })
    }
}

/// An input method's composition: `text` shown in the field the user is editing, at the caret, not yet typed.
/// Its selected part is bytes `cursor_start` to `cursor_end` of `text`; [`SPRIG_NUL`] for `cursor_start` puts the
/// caret at its end. Each replaces the last; empty `text` takes it back, and `sprig_document_text` commits it.
///
/// # Safety
///
/// `doc` is null or a live document; `text` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_compose(
    doc: *mut SprigDocument,
    text: *const c_char,
    len: usize,
    cursor_start: usize,
    cursor_end: usize,
) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live, and the string readable.
    unsafe {
        with(doc, FAILED, |d| {
            let text = utf8(text, len, "text")?;
            let cursor = (cursor_start != SPRIG_NUL).then_some((cursor_start, cursor_end));
            Ok(d.send(Input::Compose { text, cursor }))
        })
    }
}

/// A plain text field.
pub const SPRIG_FIELD_TEXT: u32 = 0;
/// `type=search`.
pub const SPRIG_FIELD_SEARCH: u32 = 1;
/// `type=email`.
pub const SPRIG_FIELD_EMAIL: u32 = 2;
/// `type=url`.
pub const SPRIG_FIELD_URL: u32 = 3;
/// `type=tel`.
pub const SPRIG_FIELD_TEL: u32 = 4;
/// `type=number`.
pub const SPRIG_FIELD_NUMBER: u32 = 5;
/// A password: keep the input method off and the keyboard from learning words.
pub const SPRIG_FIELD_PASSWORD: u32 = 6;
/// Something newer than this header knows.
pub const SPRIG_FIELD_OTHER: u32 = 255;

/// The field the user types into on the host's keyboard: see [`sprig_document_text_input`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigTextInput {
    /// The `input` element: `sprig_document_value` has what's in it.
    pub field: crate::document::SprigNode,
    /// Its border box in target pixels, where its scroll containers have it: what a system keyboard keeps clear
    /// of.
    pub rect: SprigRect,
    /// The user's caret in target pixels, as the last update drew it: where an input method's candidates go.
    pub caret: SprigRect,
    /// What it takes: [`SPRIG_FIELD_TEXT`] and the rest.
    pub kind: u32,
}

const _: () = assert!(size_of::<SprigTextInput>() == 48);

/// Writes the field the document's user is typing into on the host's keyboard to `out`; false when they aren't
/// editing one (or type on Sprig's on-screen keyboard). While it's true, a host shows its system keyboard (or a
/// console's text prompt), and turns its input method on unless it's [`SPRIG_FIELD_PASSWORD`].
///
/// # Safety
///
/// `doc` is null or a live document; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_text_input(doc: *mut SprigDocument, out: *mut SprigTextInput) -> bool {
    // SAFETY: the caller promises `doc` is null or live, and `out` null or writable.
    unsafe {
        with(doc, false, |d| {
            let Some(t) = d.doc.text_input(d.user) else {
                return Ok(false);
            };
            let s = d.scale;
            let rect = |r: sprig::Rect| SprigRect {
                x: r.x * s,
                y: r.y * s,
                width: r.w * s,
                height: r.h * s,
            };
            put(
                out,
                SprigTextInput {
                    field: handle_of(t.field),
                    rect: rect(t.rect),
                    caret: rect(t.caret),
                    kind: match t.kind {
                        FieldKind::Text => SPRIG_FIELD_TEXT,
                        FieldKind::Search => SPRIG_FIELD_SEARCH,
                        FieldKind::Email => SPRIG_FIELD_EMAIL,
                        FieldKind::Url => SPRIG_FIELD_URL,
                        FieldKind::Tel => SPRIG_FIELD_TEL,
                        FieldKind::Number => SPRIG_FIELD_NUMBER,
                        FieldKind::Password => SPRIG_FIELD_PASSWORD,
                        _ => SPRIG_FIELD_OTHER,
                    },
                },
            );
            Ok(true)
        })
    }
}

/// Puts `value` in the field the document's user is editing, all of it, as a system's text prompt returns it;
/// with `submit`, then submits it as Enter would.
///
/// # Safety
///
/// `doc` is null or a live document; `value` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_commit_text(
    doc: *mut SprigDocument,
    value: *const c_char,
    len: usize,
    submit: bool,
) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live, and the string readable.
    unsafe {
        with(doc, FAILED, |d| {
            let value = utf8(value, len, "value")?;
            let outcome = d.doc.commit_text(d.user, value, submit);
            Ok(d.response(Response::key(outcome)))
        })
    }
}

/// The mouse pointer to show for the document's user, as CSS names it (`default`, `pointer`, `text`, ...): the
/// `cursor` of the element under their pointer, with `auto` worked out. Valid until the next call on the
/// document.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_cursor(doc: *mut SprigDocument) -> SprigStr {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, SprigStr::EMPTY, |d| {
            let SprigDocument { doc, out, user, .. } = d;
            Ok(keep(out, doc.cursor(*user)))
        })
    }
}
