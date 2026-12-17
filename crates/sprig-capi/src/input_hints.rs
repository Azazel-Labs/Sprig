//! What keyboard a text field wants: its `inputmode` (else its `type`), `enterkeyhint`, `autocapitalize` and
//! `autocorrect`, for a host to show the system keyboard that fits (Steam's gamepad text input, Xbox's text
//! entry, a console's or a phone's): docs/guide.md maps each mode to them. Sprig's on-screen keyboard follows the
//! same hints.

use sprig::{Capitalize, EnterKey, InputMode, TextInputHints};

use crate::document::{SprigDocument, SprigNode};
use crate::domain::user_of;
use crate::ffi::{Fail, SprigStatus, put, with, with_status};

/// `inputmode=none`: the page shows keys of its own; open no keyboard.
pub const SPRIG_INPUT_MODE_NONE: u32 = 0;
/// Letters.
pub const SPRIG_INPUT_MODE_TEXT: u32 = 1;
/// Digits and a decimal point.
pub const SPRIG_INPUT_MODE_DECIMAL: u32 = 2;
/// Digits alone: a PIN or a code.
pub const SPRIG_INPUT_MODE_NUMERIC: u32 = 3;
/// A phone pad, with `+`, `*` and `#`.
pub const SPRIG_INPUT_MODE_TEL: u32 = 4;
/// Letters, with a search key.
pub const SPRIG_INPUT_MODE_SEARCH: u32 = 5;
/// Letters with `@` and `.` at hand.
pub const SPRIG_INPUT_MODE_EMAIL: u32 = 6;
/// Letters with `/`, `.` and `.com` at hand.
pub const SPRIG_INPUT_MODE_URL: u32 = 7;
/// `type=number`: digits with a sign and a decimal point.
pub const SPRIG_INPUT_MODE_NUMBER: u32 = 8;

/// The page didn't say: show the keyboard's usual key.
pub const SPRIG_ENTER_KEY_DEFAULT: u32 = 0;
/// A line break in a text area; in a one-line field, submits it.
pub const SPRIG_ENTER_KEY_ENTER: u32 = 1;
/// Closes the keyboard.
pub const SPRIG_ENTER_KEY_DONE: u32 = 2;
/// Submits the field, to go where it says.
pub const SPRIG_ENTER_KEY_GO: u32 = 3;
/// Moves the focus on.
pub const SPRIG_ENTER_KEY_NEXT: u32 = 4;
/// Moves the focus back.
pub const SPRIG_ENTER_KEY_PREVIOUS: u32 = 5;
/// Submits the field, to search.
pub const SPRIG_ENTER_KEY_SEARCH: u32 = 6;
/// Submits the field, to send it.
pub const SPRIG_ENTER_KEY_SEND: u32 = 7;

/// The page didn't say: capitalize as the keyboard usually does.
pub const SPRIG_CAPITALIZE_DEFAULT: u32 = 0;
/// Never.
pub const SPRIG_CAPITALIZE_NONE: u32 = 1;
/// Each sentence's first letter.
pub const SPRIG_CAPITALIZE_SENTENCES: u32 = 2;
/// Each word's first letter.
pub const SPRIG_CAPITALIZE_WORDS: u32 = 3;
/// Every letter.
pub const SPRIG_CAPITALIZE_CHARACTERS: u32 = 4;

/// What keyboard a text field wants.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SprigInputHints {
    /// The keys it wants: [`SPRIG_INPUT_MODE_TEXT`] and the rest.
    pub mode: u32,
    /// What its Enter key says and does: [`SPRIG_ENTER_KEY_DEFAULT`] and the rest.
    pub enter: u32,
    /// When letters start capitalized: [`SPRIG_CAPITALIZE_DEFAULT`] and the rest.
    pub capitalize: u32,
    /// Whether the keyboard may correct and suggest words.
    pub autocorrect: bool,
    /// A `textarea`: Enter can type line breaks. Read from the element, not set.
    pub multiline: bool,
    /// A password: keep the input method off and the keyboard from learning words.
    pub secret: bool,
}

const _: () = assert!(size_of::<SprigInputHints>() == 16);

/// The index of `v` in `all`, as the C API numbers it.
fn number<T: PartialEq>(all: &[T], v: T) -> u32 {
    all.iter().position(|x| *x == v).unwrap_or(0) as u32
}

/// The value C API number `n` names in `all`, or a failure naming `what`.
fn named<T: Copy>(all: &[T], n: u32, what: &str) -> Result<T, Fail> {
    all.get(n as usize)
        .copied()
        .ok_or_else(|| Fail::range(format!("{what} {n} isn't one this library knows")))
}

impl From<TextInputHints> for SprigInputHints {
    fn from(h: TextInputHints) -> Self {
        SprigInputHints {
            mode: number(&InputMode::ALL, h.mode),
            enter: number(&EnterKey::ALL, h.enter),
            capitalize: number(&Capitalize::ALL, h.capitalize),
            autocorrect: h.autocorrect,
            multiline: h.multiline,
            secret: h.secret,
        }
    }
}

impl SprigInputHints {
    fn hints(self) -> Result<TextInputHints, Fail> {
        Ok(TextInputHints {
            mode: named(&InputMode::ALL, self.mode, "input mode")?,
            enter: named(&EnterKey::ALL, self.enter, "Enter key")?,
            capitalize: named(&Capitalize::ALL, self.capitalize, "capitalize value")?,
            autocorrect: self.autocorrect,
            multiline: self.multiline,
            secret: self.secret,
        })
    }
}

/// Writes what keyboard the field `user` (1 to 8) is editing wants to `out`; false when they aren't editing one.
/// It's there whichever keyboard they type on: a host showing its own reads it when `sprig_document_text_input`
/// says the document's user is typing, and a split-screen game reads it for each player.
///
/// # Safety
///
/// `doc` is null or a live document; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_input_hints(
    doc: *mut SprigDocument,
    user: u32,
    out: *mut SprigInputHints,
) -> bool {
    // SAFETY: the caller promises `doc` is null or live, and `out` null or writable.
    unsafe {
        with(doc, false, |d| {
            let Some(h) = d.doc.input_hints(user_of(user)?) else {
                return Ok(false);
            };
            put(out, h.into());
            Ok(true)
        })
    }
}

/// Writes what keyboard text field `node` wants to `out`; false when it isn't a text field.
///
/// # Safety
///
/// `doc` is null or a live document; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_input_hints_of(
    doc: *mut SprigDocument,
    node: SprigNode,
    out: *mut SprigInputHints,
) -> bool {
    // SAFETY: the caller promises `doc` is null or live, and `out` null or writable.
    unsafe {
        with(doc, false, |d| {
            let Some(h) = d.doc.input_hints_of(d.node(node)?) else {
                return Ok(false);
            };
            put(out, h.into());
            Ok(true)
        })
    }
}

/// Gives text field `node` the keyboard `hints` say, as its attributes: `inputmode` (`type=number` for
/// [`SPRIG_INPUT_MODE_NUMBER`]), `enterkeyhint`, `autocapitalize`, `autocorrect`, and `type=password` for a
/// secret `input`. `multiline` is the element's and isn't set. Fails when `node` isn't a text field, or a number
/// in `hints` isn't one this library knows.
///
/// # Safety
///
/// `doc` is null or a live document; `hints` is readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_input_hints(
    doc: *mut SprigDocument,
    node: SprigNode,
    hints: *const SprigInputHints,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and `hints` readable.
    unsafe {
        with_status(doc, |d| {
            let hints = hints.as_ref().ok_or_else(|| Fail::null("hints"))?.hints()?;
            let n = d.node(node)?;
            if !d.doc.is_text_field(n) {
                return Err(Fail::range("the node isn't a text field".to_string()));
            }
            d.doc.set_input_hints(n, hints);
            Ok(())
        })
    }
}

/// The Rust hints for C's, for the immediate-mode API.
pub(crate) fn hints_of(h: &SprigInputHints) -> Result<TextInputHints, Fail> {
    h.hints()
}
