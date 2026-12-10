//! Documents: a page from HTML and CSS, its input, and its updates.
//!
//! Positions given to and taken from a document are in the target's pixels, as given to `sprig_document_update`:
//! CSS pixels times its scale. Strings returned by a document stay valid until the next call on it.

use std::ffi::c_char;
use std::sync::atomic::{AtomicU64, Ordering};

use sprig::dom::NodeKind;
use sprig::{
    Button, Damage, DensitySource, Document, DragData, DragItem, DragKind, Input, InputDistances, KeyEvent, KeyOutcome,
    Modifiers, NodeId, PadAxis, PadButton, Pointer, PointerKind, Response, ScreenDensity, Template, User, Viewport,
};

use crate::ffi::{
    Fail, Handle, SPRIG_ERROR_FORMAT, SPRIG_ERROR_IO, SPRIG_ERROR_STATE, SprigStatus, SprigStr, free, guard, handle,
    keep, put, status, utf8, with, with_status,
};

/// A page: its markup, style sheets, fonts, layout, input state and the frame its last update made. Make one with
/// [`sprig_document_from_html`] or [`sprig_document_open`], and free it with [`sprig_document_free`].
pub struct SprigDocument {
    pub(crate) doc: Document,
    /// Which document this is, for a core to tell when it's given another.
    pub(crate) id: u64,
    /// How many updates it had.
    pub(crate) seq: u64,
    /// What its last update changed, kept until the next update gives it back.
    pub(crate) damage: Option<Damage>,
    /// The target's size in pixels, and the scale, of the last update.
    pub(crate) size: (u32, u32),
    pub(crate) scale: f32,
    /// Who input comes from.
    pub(crate) user: User,
    /// The last string handed out.
    pub(crate) out: String,
    /// The templates made, to find by their handles.
    pub(crate) templates: Vec<Template>,
    /// The strings of the last dropped item handed out.
    item_out: [String; 4],
    poisoned: bool,
}

impl Handle for SprigDocument {
    const NAME: &'static str = "document";

    fn poisoned(&mut self) -> &mut bool {
        &mut self.poisoned
    }
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl SprigDocument {
    fn new(doc: Document) -> SprigDocument {
        SprigDocument {
            doc,
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            seq: 0,
            damage: None,
            size: (1, 1),
            scale: 1.0,
            user: User::FIRST,
            out: String::new(),
            templates: Vec::new(),
            item_out: Default::default(),
            poisoned: false,
        }
    }

    /// The live node handle `h` stands for.
    pub(crate) fn node(&self, h: SprigNode) -> Result<NodeId, Fail> {
        NodeId::from_bits(h)
            .filter(|&n| self.doc.tree().get(n).is_some())
            .ok_or_else(|| Fail::range(format!("{h:#x} isn't a node of this document (removed, or never one)")))
    }

    /// A position in target pixels, in CSS pixels.
    fn css(&self, x: f32, y: f32) -> (f32, f32) {
        (x / self.scale, y / self.scale)
    }

    /// Sends `input` from the document's user, and says what it did.
    pub(crate) fn send(&mut self, input: Input<'_>) -> SprigResponse {
        let r = self.doc.input(self.user, input);
        self.response(r)
    }

    pub(crate) fn response(&mut self, r: Response) -> SprigResponse {
        let (outcome, node) = outcome(r.outcome);
        SprigResponse {
            taken: r.taken,
            outcome,
            node: node.map_or(SPRIG_NO_NODE, handle_of),
            unscrolled_x: r.unscrolled.0 * self.scale,
            unscrolled_y: r.unscrolled.1 * self.scale,
        }
    }
}

/// An element or text node of a document: a number the document hands out, the same for the same node, 0 for none.
/// It stays the node's while the node is in the document; once the node is removed, the number names nothing (a
/// call given it fails with [`SPRIG_ERROR_RANGE`](crate::ffi::SPRIG_ERROR_RANGE)), even after its place is reused.
pub type SprigNode = u64;

/// No node.
pub const SPRIG_NO_NODE: SprigNode = 0;

/// The handle of `node`: its id's bits, the same each time.
pub(crate) fn handle_of(node: NodeId) -> SprigNode {
    node.to_bits()
}

/// What a document's update changed, which a core redraws: nothing, some commands in place, a splice of commands
/// out and in, or everything. A core does what each needs by itself; it's for a host's own decisions (whether to
/// present a new frame, say).
pub type SprigDamage = u32;

/// Nothing changed: the last frame is still right (running transitions move with the clock alone).
pub const SPRIG_DAMAGE_NONE: SprigDamage = 0;
/// Some commands changed in place: a color, a hover, a caret.
pub const SPRIG_DAMAGE_PAINT: SprigDamage = 1;
/// Commands were taken out and others put in: a scroll container's children sliding into and out of view.
pub const SPRIG_DAMAGE_SPLICE: SprigDamage = 2;
/// Everything is new.
pub const SPRIG_DAMAGE_FULL: SprigDamage = 3;
/// The update failed: [`sprig_last_error`](crate::ffi::sprig_last_error) says why.
pub const SPRIG_DAMAGE_ERROR: SprigDamage = u32::MAX;

/// What an input did that's the host's to act on (see [`SprigResponse::outcome`]): nothing.
pub const SPRIG_OUTCOME_IGNORED: u32 = 0;
/// The focus moved to the node, and its scroll containers scrolled to show it.
pub const SPRIG_OUTCOME_FOCUSED: u32 = 1;
/// Taken, with nothing more to do yet: Space pressing a button.
pub const SPRIG_OUTCOME_PRESSED: u32 = 2;
/// The node, a button or link, was activated, as a click would: what that does is the host's to do.
pub const SPRIG_OUTCOME_ACTIVATED: u32 = 3;
/// The node's value, a text field's or range input's, changed; the node, a checkbox or radio button, was checked
/// or unchecked; or the node, a select, chose another option: [`sprig_document_value`],
/// [`sprig_document_checked`](crate::controls::sprig_document_checked) and
/// [`sprig_document_selected_option`](crate::controls::sprig_document_selected_option) have it.
pub const SPRIG_OUTCOME_EDITED: u32 = 4;
/// The caret or selection in the node, a text field, moved.
pub const SPRIG_OUTCOME_CARET: u32 = 5;
/// Enter in the node, a text field: what submitting does is the host's to do. (Enter in a textarea types a line
/// break instead.)
pub const SPRIG_OUTCOME_SUBMITTED: u32 = 6;
/// The user copied text: [`sprig_document_copied`] has it, for the host's clipboard.
pub const SPRIG_OUTCOME_COPIED: u32 = 7;
/// The user cut text from the node: copied, and deleted.
pub const SPRIG_OUTCOME_CUT: u32 = 8;
/// The user asked to paste into the node: the host sends its clipboard's text with [`sprig_document_text`].
pub const SPRIG_OUTCOME_PASTE: u32 = 9;
/// A key scrolled the node, a scroll container.
pub const SPRIG_OUTCOME_SCROLLED: u32 = 10;
/// A drag was dropped on the node, a drop target: [`sprig_document_dropped_item`] has what it carried.
pub const SPRIG_OUTCOME_DROPPED: u32 = 11;
/// Something newer than this header knows.
pub const SPRIG_OUTCOME_OTHER: u32 = 255;

/// An outcome's number, and the node it names.
fn outcome(o: KeyOutcome) -> (u32, Option<NodeId>) {
    match o {
        KeyOutcome::Ignored => (SPRIG_OUTCOME_IGNORED, None),
        KeyOutcome::Focused(n) => (SPRIG_OUTCOME_FOCUSED, Some(n)),
        KeyOutcome::Pressed => (SPRIG_OUTCOME_PRESSED, None),
        KeyOutcome::Activated(n) => (SPRIG_OUTCOME_ACTIVATED, Some(n)),
        KeyOutcome::Edited(n) => (SPRIG_OUTCOME_EDITED, Some(n)),
        KeyOutcome::Caret(n) => (SPRIG_OUTCOME_CARET, Some(n)),
        KeyOutcome::Submitted(n) => (SPRIG_OUTCOME_SUBMITTED, Some(n)),
        KeyOutcome::Copied(n) => (SPRIG_OUTCOME_COPIED, Some(n)),
        KeyOutcome::Cut(n) => (SPRIG_OUTCOME_CUT, Some(n)),
        KeyOutcome::Paste(n) => (SPRIG_OUTCOME_PASTE, Some(n)),
        KeyOutcome::Scrolled(n) => (SPRIG_OUTCOME_SCROLLED, Some(n)),
        KeyOutcome::Dropped(n) => (SPRIG_OUTCOME_DROPPED, Some(n)),
        _ => (SPRIG_OUTCOME_OTHER, None),
    }
}

/// What an input did.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigResponse {
    /// Whether the page took it: the pointer is over one of its elements (not the root or the body), a button
    /// went down on one, a key or text did something. A host that shares input with a game passes on what
    /// wasn't taken.
    pub taken: bool,
    /// What it did that's the host's to act on: [`SPRIG_OUTCOME_IGNORED`] and the rest.
    pub outcome: u32,
    /// The node the outcome names, or [`SPRIG_NO_NODE`].
    pub node: SprigNode,
    /// Of a scroll, what no scroll container on the page took, in target pixels: the host scrolls its view by it,
    /// or passes it on.
    pub unscrolled_x: f32,
    pub unscrolled_y: f32,
}

/// A rectangle in target pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SprigRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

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

/// The response to give when an input fails: nothing taken.
pub(crate) const FAILED: SprigResponse = SprigResponse {
    taken: false,
    outcome: SPRIG_OUTCOME_IGNORED,
    node: SPRIG_NO_NODE,
    unscrolled_x: 0.0,
    unscrolled_y: 0.0,
};

/// Makes a document from a page's HTML (`len` bytes, or [`SPRIG_NUL`](crate::ffi::SPRIG_NUL) for a NUL-terminated
/// string), with its `<style>` elements. Problems in it are diagnostics ([`sprig_document_diagnostics`]), not
/// failures. Returns null on a failure (the HTML isn't UTF-8).
///
/// # Safety
///
/// `html` points to `len` readable bytes (to a NUL byte, for `SPRIG_NUL`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_from_html(html: *const c_char, len: usize) -> *mut SprigDocument {
    guard(std::ptr::null_mut(), || {
        // SAFETY: the caller promises `len` readable bytes at `html`.
        let html = unsafe { utf8(html, len, "html") }?;
        let doc = Document::from_html("page.html", html);
        Ok(Box::into_raw(Box::new(SprigDocument::new(doc))))
    })
}

/// Makes a document from an HTML file at `path` (UTF-8), with the style sheets it links, read from beside it.
/// Returns null on a failure: [`SPRIG_ERROR_IO`] when the file can't be read.
///
/// # Safety
///
/// `path` points to `len` readable bytes (to a NUL byte, for `SPRIG_NUL`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_open(path: *const c_char, len: usize) -> *mut SprigDocument {
    guard(std::ptr::null_mut(), || {
        // SAFETY: the caller promises `len` readable bytes at `path`.
        let path = unsafe { utf8(path, len, "path") }?;
        let doc = Document::open(path).map_err(|e| Fail::new(SPRIG_ERROR_IO, format!("can't read {path}: {e}")))?;
        Ok(Box::into_raw(Box::new(SprigDocument::new(doc))))
    })
}

/// For live reload: carries what users did in `old`, an earlier version of the same page, over to `doc`, a new
/// one not updated yet. Scrolled places, focus, the text selection, and what's been typed, checked and picked
/// come along; elements are matched by `id`, or by their place under the nearest element with one. A control
/// whose markup changed keeps the new markup's value. Free `old` after.
///
/// # Safety
///
/// `doc` and `old` are null or live, different documents.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_keep_state_from(
    doc: *mut SprigDocument,
    old: *mut SprigDocument,
) -> SprigStatus {
    if std::ptr::eq(doc, old) {
        return status(|| Err(Fail::new(SPRIG_ERROR_STATE, "doc and old are the same document")));
    }
    // SAFETY: the caller promises both are null or live, and they're different, so the borrows don't overlap.
    unsafe {
        with_status(doc, |d| {
            let old = handle(old)?;
            d.doc.keep_state_from(&old.doc);
            Ok(())
        })
    }
}

/// Frees a document. Null does nothing. A core that drew it draws whatever it's given next from scratch.
///
/// # Safety
///
/// `doc` is null or a document from this library that isn't used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_free(doc: *mut SprigDocument) {
    // SAFETY: the caller promises `doc` is null or a document made by `Box::into_raw` and not used again.
    unsafe { free(doc) }
}

/// Adds an author style sheet after the page's own (`name` is for diagnostics).
///
/// # Safety
///
/// `doc` is null or a live document; `name` and `css` point to as many readable bytes as their lengths say.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_stylesheet(
    doc: *mut SprigDocument,
    name: *const c_char,
    name_len: usize,
    css: *const c_char,
    css_len: usize,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and the strings readable.
    unsafe {
        with_status(doc, |d| {
            let name = utf8(name, name_len, "name")?;
            let css = utf8(css, css_len, "css")?;
            d.doc.set_stylesheet(name, css);
            Ok(())
        })
    }
}

/// Decodes an image file's `len` bytes (PNG, QOI, BMP, TGA, DDS or KTX2, told apart by their first bytes) and
/// shows it in every `img` whose `src` is `src`, replacing one given before under that name. Fails with
/// [`SPRIG_ERROR_FORMAT`] when the bytes aren't an image it reads. The bytes are copied (or decoded) before it
/// returns.
///
/// # Safety
///
/// `doc` is null or a live document; `src` and `bytes` point to as many readable bytes as their lengths say.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_load_image(
    doc: *mut SprigDocument,
    src: *const c_char,
    src_len: usize,
    bytes: *const u8,
    len: usize,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and `src` and `bytes` readable.
    unsafe {
        with_status(doc, |d| {
            let src = utf8(src, src_len, "src")?;
            let bytes = byte_slice(bytes, len, "bytes")?;
            d.doc
                .load_image(src, bytes)
                .map_err(|e| Fail::new(SPRIG_ERROR_FORMAT, format!("{src}: {e}")))
        })
    }
}

/// Shows `width` by `height` straight-alpha RGBA8 pixels, rows top to bottom (`width * height * 4` bytes at
/// `pixels`, copied before it returns), in every `img` whose `src` is `src`: for an image the host made or decoded
/// itself.
///
/// # Safety
///
/// `doc` is null or a live document; `src` points to as many readable bytes as `src_len` says, and `pixels` to
/// `width * height * 4`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_image_rgba(
    doc: *mut SprigDocument,
    src: *const c_char,
    src_len: usize,
    width: u32,
    height: u32,
    pixels: *const u8,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, `src` readable and `pixels` as many bytes as its size.
    unsafe {
        with_status(doc, |d| {
            let src = utf8(src, src_len, "src")?;
            let len = (width as usize)
                .checked_mul(height as usize)
                .and_then(|n| n.checked_mul(4))
                .ok_or_else(|| Fail::new(SPRIG_ERROR_FORMAT, format!("{width} by {height} is too big")))?;
            let pixels = byte_slice(pixels, len, "pixels")?.to_vec();
            let image = sprig::sprig_image::Image::from_rgba8(width, height, pixels)
                .map_err(|e| Fail::new(SPRIG_ERROR_FORMAT, format!("{src}: {e}")))?;
            d.doc.set_image(src, std::sync::Arc::new(image));
            Ok(())
        })
    }
}

/// Forgets the image given under `src`: the `img`s showing it are empty until another is.
///
/// # Safety
///
/// `doc` is null or a live document; `src` points to as many readable bytes as `src_len` says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_remove_image(
    doc: *mut SprigDocument,
    src: *const c_char,
    src_len: usize,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and `src` readable.
    unsafe {
        with_status(doc, |d| {
            let src = utf8(src, src_len, "src")?;
            d.doc.remove_image(src);
            Ok(())
        })
    }
}

/// `len` bytes at `ptr`, which may be null only when `len` is 0.
///
/// # Safety
///
/// `ptr` is null or points to `len` readable bytes that stay unchanged while they're used.
unsafe fn byte_slice<'a>(ptr: *const u8, len: usize, what: &str) -> Result<&'a [u8], Fail> {
    match ptr.is_null() {
        true if len == 0 => Ok(&[]),
        true => Err(Fail::null(what)),
        // SAFETY: the caller promises `len` readable bytes at `ptr`.
        false => Ok(unsafe { std::slice::from_raw_parts(ptr, len) }),
    }
}

/// Sets the document's clock, in seconds: what transitions, animations and carets run on. A host sets it every
/// frame, before [`sprig_document_update`].
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_time(doc: *mut SprigDocument, seconds: f64) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with_status(doc, |d| {
            d.doc.set_time(seconds);
            Ok(())
        })
    }
}

/// Whether a transition or animation is running, so the clock moving changes what's drawn.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_is_animating(doc: *mut SprigDocument) -> bool {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe { with(doc, false, |d| Ok(d.doc.is_animating())) }
}

/// Nothing told the document how dense its screen is (see [`sprig_document_set_screen_density`]).
pub const SPRIG_DENSITY_UNKNOWN: u32 = 0;
/// The screen's density is an estimate: from the kind of device, a pixel ratio, a model with no table entry.
pub const SPRIG_DENSITY_GUESSED: u32 = 1;
/// The screen's density is from its own report of its size (a monitor's EDID, the system's display size).
pub const SPRIG_DENSITY_MEASURED: u32 = 2;

/// Tells the document how many CSS pixels make an inch on the glass of the screen it's shown on, and how sure
/// that is ([`SPRIG_DENSITY_GUESSED`] or [`SPRIG_DENSITY_MEASURED`]; [`SPRIG_DENSITY_UNKNOWN`] goes back to CSS's
/// inch of 96). Input distances (how far a press moves before it drags) are lengths on the glass, so they follow
/// it. A host tells it when it opens and when the window moves to another screen or its scale changes. A
/// density out of 30 to 800 is a wrong report: a measured one is refused, a guessed one taken as unknown.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_screen_density(
    doc: *mut SprigDocument,
    css_px_per_inch: f32,
    source: u32,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with_status(doc, |d| {
            let screen = match source {
                SPRIG_DENSITY_UNKNOWN => ScreenDensity::UNKNOWN,
                SPRIG_DENSITY_GUESSED => ScreenDensity::guessed(css_px_per_inch),
                SPRIG_DENSITY_MEASURED => ScreenDensity::measured(css_px_per_inch, 1.0).ok_or_else(|| {
                    Fail::range(format!("{css_px_per_inch} CSS pixels an inch is no screen's density"))
                })?,
                s => return Err(Fail::range(format!("{s} isn't a density source"))),
            };
            d.doc.set_screen_density(screen);
            Ok(())
        })
    }
}

/// How many CSS pixels make an inch on the document's screen (96 until a host says), with how sure that is in
/// `source` ([`SPRIG_DENSITY_UNKNOWN`] and the rest) when it isn't null. 96 for a null or unusable document.
///
/// # Safety
///
/// `doc` is null or a live document; `source` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_screen_density(doc: *mut SprigDocument, source: *mut u32) -> f32 {
    // SAFETY: the caller promises `doc` is null or live.
    let screen = unsafe { with(doc, ScreenDensity::UNKNOWN, |d| Ok(d.doc.screen_density())) };
    if !source.is_null() {
        let s = match screen.source {
            DensitySource::Unknown => SPRIG_DENSITY_UNKNOWN,
            DensitySource::Guessed => SPRIG_DENSITY_GUESSED,
            DensitySource::Measured => SPRIG_DENSITY_MEASURED,
        };
        // SAFETY: the caller promises a non-null `source` writable.
        unsafe { source.write(s) };
    }
    screen.css_px_per_inch
}

/// Sets how far, in inches on the glass, input moves before it means something else: `drag`, how far a mouse or
/// pen moves pressing a draggable element before it drags it; `touch_slop`, how far a finger moves before it
/// drags rather than taps; `multi_click`, how near clicks land to count together and how far a press moves before
/// it selects text. A value that's not above 0 keeps its default (4/96, 8/96 and 4/96 of an inch).
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_input_distances(
    doc: *mut SprigDocument,
    drag: f32,
    touch_slop: f32,
    multi_click: f32,
) -> SprigStatus {
    let or = |v: f32, default: f32| if v > 0.0 && v.is_finite() { v } else { default };
    let base = InputDistances::default();
    let distances = InputDistances {
        drag: or(drag, base.drag),
        touch_slop: or(touch_slop, base.touch_slop),
        multi_click: or(multi_click, base.multi_click),
    };
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with_status(doc, |d| {
            d.doc.set_input_distances(distances);
            Ok(())
        })
    }
}

/// `inches` on the glass of the document's screen, in CSS pixels, as near as its density is known.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_inches(doc: *mut SprigDocument, inches: f32) -> f32 {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe { with(doc, ScreenDensity::UNKNOWN.px(inches), |d| Ok(d.doc.inches(inches))) }
}

/// A screen's size on the glass from its monitor's EDID (`len` bytes at `edid`), in millimeters written to `mm[0]`
/// across and `mm[1]` down: false, writing nothing, when it's not an EDID or says no size (a projector's). With
/// the screen's size in pixels and the scale, that's its density: device pixels an inch over the scale.
///
/// # Safety
///
/// `edid` is null or points to `len` readable bytes; `mm` is null or points to two writable floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_edid_size_mm(edid: *const u8, len: usize, mm: *mut f32) -> bool {
    if edid.is_null() || mm.is_null() {
        return false;
    }
    // SAFETY: the caller promises `len` readable bytes at a non-null `edid`.
    let bytes = unsafe { std::slice::from_raw_parts(edid, len) };
    let Some((w, h)) = sprig::edid_size_mm(bytes) else {
        return false;
    };
    // SAFETY: the caller promises two writable floats at a non-null `mm`.
    unsafe {
        mm.write(w);
        mm.add(1).write(h);
    }
    true
}

/// Brings the document's frame up to date for a target `width` by `height` pixels at `scale` pixels per CSS pixel
/// (the page lays out `width / scale` CSS pixels wide), doing only the work what changed since the last update
/// needs, and returns what changed. Input sent since is part of it. Call it once a frame, then
/// `sprig_core_update`.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_update(
    doc: *mut SprigDocument,
    width: u32,
    height: u32,
    scale: f32,
) -> SprigDamage {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, SPRIG_DAMAGE_ERROR, |d| {
            if !(scale.is_finite() && scale > 0.0) {
                return Err(Fail::range(format!("a scale of {scale} isn't above 0")));
            }
            if let Some(old) = d.damage.take() {
                d.doc.give_back_damage(old);
            }
            let (width, height) = (width.max(1), height.max(1));
            let damage = d.doc.update(Viewport {
                width: width as f32 / scale,
                height: height as f32 / scale,
                auto_height: false,
            });
            d.size = (width, height);
            d.scale = scale;
            d.seq += 1;
            let kind = match &damage {
                Damage::None => SPRIG_DAMAGE_NONE,
                Damage::Paint(_) => SPRIG_DAMAGE_PAINT,
                Damage::Splice(_) => SPRIG_DAMAGE_SPLICE,
                Damage::Full => SPRIG_DAMAGE_FULL,
            };
            d.damage = Some(damage);
            Ok(kind)
        })
    }
}

/// Writes the size of the laid-out page, in target pixels, to `width` and `height` (either may be null): taller
/// than the target when the page scrolls.
///
/// # Safety
///
/// `doc` is null or a live document; `width` and `height` are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_page_size(
    doc: *mut SprigDocument,
    width: *mut f32,
    height: *mut f32,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and the outputs null or writable.
    unsafe {
        with_status(doc, |d| {
            let frame = d.doc.current().ok_or_else(not_updated)?;
            let (w, h) = frame.layout.size;
            put(width, w * d.scale);
            put(height, h * d.scale);
            Ok(())
        })
    }
}

fn not_updated() -> Fail {
    Fail::new(
        SPRIG_ERROR_STATE,
        "the document has no frame yet: call sprig_document_update first",
    )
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

/// The element whose `id` attribute is `id`, or [`SPRIG_NO_NODE`].
///
/// # Safety
///
/// `doc` is null or a live document; `id` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_element(doc: *mut SprigDocument, id: *const c_char, len: usize) -> SprigNode {
    // SAFETY: the caller promises `doc` is null or live, and the string readable.
    unsafe {
        with(doc, SPRIG_NO_NODE, |d| {
            let id = utf8(id, len, "id")?;
            Ok(d.doc.element_by_id(id).map_or(SPRIG_NO_NODE, handle_of))
        })
    }
}

/// Replaces a text node's text, or an element's first text child's. Fails with
/// [`SPRIG_ERROR_RANGE`](crate::ffi::SPRIG_ERROR_RANGE) for an element with no text in it.
///
/// # Safety
///
/// `doc` is null or a live document; `text` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_text(
    doc: *mut SprigDocument,
    node: SprigNode,
    text: *const c_char,
    len: usize,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and the string readable.
    unsafe {
        with_status(doc, |d| {
            let t = utf8(text, len, "text")?;
            let n = d.node(node)?;
            let tree = d.doc.tree();
            let is_text = |n: NodeId| tree.get(n).is_some_and(|x| matches!(x.kind, NodeKind::Text(_)));
            let target = if is_text(n) {
                n
            } else {
                tree.children(n)
                    .find(|&c| is_text(c))
                    .ok_or_else(|| Fail::range(format!("node {node} has no text in it")))?
            };
            d.doc.set_text(target, t);
            Ok(())
        })
    }
}

/// Adds class `name` to an element, or takes it away when `on` is false.
///
/// # Safety
///
/// `doc` is null or a live document; `name` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_class(
    doc: *mut SprigDocument,
    node: SprigNode,
    name: *const c_char,
    len: usize,
    on: bool,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and the string readable.
    unsafe {
        with_status(doc, |d| {
            let name = utf8(name, len, "class")?;
            let n = d.node(node)?;
            d.doc.set_class(n, name, on);
            Ok(())
        })
    }
}

/// Sets attribute `name` of an element to `value`, or removes it when `value` is null.
///
/// # Safety
///
/// `doc` is null or a live document; `name` and `value` (when not null) point to as many readable bytes as their
/// lengths say.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_attr(
    doc: *mut SprigDocument,
    node: SprigNode,
    name: *const c_char,
    name_len: usize,
    value: *const c_char,
    value_len: usize,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and the strings readable.
    unsafe {
        with_status(doc, |d| {
            let name = utf8(name, name_len, "name")?;
            let value = if value.is_null() {
                None
            } else {
                Some(utf8(value, value_len, "value")?)
            };
            let n = d.node(node)?;
            d.doc.set_attr(n, name, value);
            Ok(())
        })
    }
}

/// A text field's value, as typed (a textarea's with its line breaks); a range input's number, as text; a checkbox's or radio button's `value` (`on`
/// without one); a select's chosen option's `value` (or its text). Empty for a node that's none of these. Valid until the next call on the document.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_value(doc: *mut SprigDocument, node: SprigNode) -> SprigStr {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, SprigStr::EMPTY, |d| {
            let n = d.node(node)?;
            let SprigDocument { doc, out, .. } = d;
            Ok(keep(out, doc.value(n).unwrap_or("")))
        })
    }
}

/// Writes where an element is drawn in the last frame to `out`, in target pixels: its border box, moved by the
/// scroll containers it's in. Fails with [`SPRIG_ERROR_RANGE`](crate::ffi::SPRIG_ERROR_RANGE) when it isn't
/// drawn.
///
/// # Safety
///
/// `doc` is null or a live document; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_element_rect(
    doc: *mut SprigDocument,
    node: SprigNode,
    out: *mut SprigRect,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and `out` null or writable.
    unsafe {
        with_status(doc, |d| {
            let n = d.node(node)?;
            let r = d
                .doc
                .element_rect(n)
                .ok_or_else(|| Fail::range(format!("node {node} isn't drawn")))?;
            let s = d.scale;
            put(
                out,
                SprigRect {
                    x: r.x * s,
                    y: r.y * s,
                    width: r.w * s,
                    height: r.h * s,
                },
            );
            Ok(())
        })
    }
}

/// The system's drag came over the target (see [`sprig_document_drag`]).
pub const SPRIG_DRAG_ENTER: u32 = 0;
/// The system's drag moved over the target.
pub const SPRIG_DRAG_OVER: u32 = 1;
/// The system's drag left the target, or was called off.
pub const SPRIG_DRAG_LEAVE: u32 = 2;
/// The system's drag was dropped on the target.
pub const SPRIG_DRAG_DROP: u32 = 3;

/// A dragged item that's a file (see [`SprigDragItem::kind`]).
pub const SPRIG_DRAG_FILE: u32 = 0;
/// A dragged item that's text.
pub const SPRIG_DRAG_TEXT: u32 = 1;
/// A dragged item that's a link.
pub const SPRIG_DRAG_URL: u32 = 2;
/// A dragged item of the page's own (an element dragged on it), of the kind its `mime` names.
pub const SPRIG_DRAG_OTHER: u32 = 3;

/// One thing a drag carries, its strings each as a pointer and a length in bytes. Given to Sprig, a string
/// needn't end with a NUL byte (or its length is [`SPRIG_NUL`](crate::ffi::SPRIG_NUL) when it does), and one
/// that's absent is null with length 0. From Sprig, each ends with a NUL byte that isn't counted.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigDragItem {
    /// [`SPRIG_DRAG_FILE`] and the rest.
    pub kind: u32,
    /// Its MIME type (`image/png`): for a file given only a path, guessed from its extension when empty.
    pub mime: *const c_char,
    pub mime_len: usize,
    /// A file's name.
    pub name: *const c_char,
    pub name_len: usize,
    /// A file's path, where the host has one: its name is the path's last part when `name` is empty.
    pub path: *const c_char,
    pub path_len: usize,
    /// The text, the link, or what an element dragged on the page carries (its `drag-value`).
    pub value: *const c_char,
    pub value_len: usize,
}

impl SprigDragItem {
    /// The item, from the host.
    ///
    /// # Safety
    ///
    /// Its strings point to as many readable bytes as their lengths say.
    unsafe fn read(&self) -> Result<DragItem, Fail> {
        // SAFETY: the caller promises the strings readable.
        let (mime, name, path, value) = unsafe {
            (
                utf8(self.mime, self.mime_len, "mime")?,
                utf8(self.name, self.name_len, "name")?,
                utf8(self.path, self.path_len, "path")?,
                utf8(self.value, self.value_len, "value")?,
            )
        };
        let mut item = match self.kind {
            SPRIG_DRAG_FILE if !path.is_empty() => DragItem::file(path),
            SPRIG_DRAG_FILE => DragItem::named_file(name, mime),
            SPRIG_DRAG_TEXT => DragItem::text(value),
            SPRIG_DRAG_URL => DragItem::url(value),
            SPRIG_DRAG_OTHER => DragItem::custom(mime, value),
            k => return Err(Fail::range(format!("{k} isn't a kind of dragged item"))),
        };
        if self.kind == SPRIG_DRAG_FILE {
            if !name.is_empty() {
                item.name = name.to_owned();
            }
            if !mime.is_empty() {
                item.mime = mime.to_owned();
            }
        }
        Ok(item)
    }
}

/// The system's drag (files from the desktop, text or a link from another program) coming over the target,
/// moving, leaving or dropped: `phase` is [`SPRIG_DRAG_ENTER`] and the rest, at (`x`, `y`) in target pixels.
/// `items` (`count` of them) is what it carries: at the enter, and at the drop when the host knows more then (or
/// sends no enter); null with 0 otherwise. The response's `taken` says whether a drop target there takes it, for
/// the host's cursor; a drop on one is [`SPRIG_OUTCOME_DROPPED`].
///
/// # Safety
///
/// `doc` is null or a live document; `items` is null or points to `count` readable items, whose strings are
/// readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_drag(
    doc: *mut SprigDocument,
    phase: u32,
    x: f32,
    y: f32,
    items: *const SprigDragItem,
    count: usize,
) -> SprigResponse {
    // SAFETY: the caller promises `doc` is null or live, and `items` null or `count` readable items.
    unsafe {
        with(doc, FAILED, |d| {
            let given = if items.is_null() {
                if count != 0 {
                    return Err(Fail::null("items"));
                }
                &[][..]
            } else {
                std::slice::from_raw_parts(items, count)
            };
            let data = DragData::new(given.iter().map(|i| i.read()).collect::<Result<_, _>>()?);
            let (x, y) = d.css(x, y);
            let input = match phase {
                SPRIG_DRAG_ENTER => Input::DragEnter { data: &data, x, y },
                SPRIG_DRAG_OVER => Input::DragOver { x, y },
                SPRIG_DRAG_LEAVE => Input::DragLeave,
                SPRIG_DRAG_DROP => Input::Drop {
                    data: (!given.is_empty()).then_some(&data),
                    x,
                    y,
                },
                p => return Err(Fail::range(format!("{p} isn't a drag phase"))),
            };
            Ok(d.send(input))
        })
    }
}

/// How many items the document's user dropped since the last update (on the node a [`SPRIG_OUTCOME_DROPPED`]
/// names), from the system or dragged on the page: 0 when nothing was.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_dropped_count(doc: *mut SprigDocument) -> usize {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, 0, |d| {
            Ok(d.doc.dropped(d.user).map_or(0, |(_, data)| data.items.len()))
        })
    }
}

/// Item `index` of what the document's user dropped since the last update, written to `item`: its strings are
/// valid until the next call on the document. False when there's no such item.
///
/// # Safety
///
/// `doc` is null or a live document; `item` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_dropped_item(
    doc: *mut SprigDocument,
    index: usize,
    item: *mut SprigDragItem,
) -> bool {
    // SAFETY: the caller promises `doc` is null or live, and `item` null or writable.
    unsafe {
        with(doc, false, |d| {
            let out = item.as_mut().ok_or_else(|| Fail::null("item"))?;
            let SprigDocument {
                doc, user, item_out, ..
            } = d;
            let Some(i) = doc.dropped(*user).and_then(|(_, data)| data.items.get(index)) else {
                return Ok(false);
            };
            let [mime, name, path, value] = item_out;
            let (mime, name, path, value) = (
                keep(mime, &i.mime),
                keep(name, &i.name),
                keep(path, &i.path),
                keep(value, &i.value),
            );
            *out = SprigDragItem {
                kind: match i.kind {
                    DragKind::File => SPRIG_DRAG_FILE,
                    DragKind::Text => SPRIG_DRAG_TEXT,
                    DragKind::Url => SPRIG_DRAG_URL,
                    _ => SPRIG_DRAG_OTHER,
                },
                mime: mime.ptr,
                mime_len: mime.len,
                name: name.ptr,
                name_len: name.len,
                path: path.ptr,
                path_len: path.len,
                value: value.ptr,
                value_len: value.len,
            };
            Ok(true)
        })
    }
}

/// The text last copied or cut ([`SPRIG_OUTCOME_COPIED`], [`SPRIG_OUTCOME_CUT`]), for the host's clipboard. Valid
/// until the next call on the document.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_copied(doc: *mut SprigDocument) -> SprigStr {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, SprigStr::EMPTY, |d| {
            let SprigDocument { doc, out, .. } = d;
            Ok(keep(out, doc.copied()))
        })
    }
}

/// Every problem found in the page's markup and CSS so far, as text with source lines and fixes: empty when there
/// are none. Valid until the next call on the document.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_diagnostics(doc: *mut SprigDocument) -> SprigStr {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, SprigStr::EMPTY, |d| {
            let mut all = d.doc.diagnostics();
            if let Some(frame) = d.doc.current() {
                all.extend(frame.diagnostics.iter().cloned());
            }
            let rendered = d.doc.render_diagnostics(&all);
            Ok(keep(&mut d.out, &rendered))
        })
    }
}

/// An image Sprig made: `width` by `height` pixels of straight-alpha RGBA8, rows top to bottom, `len` bytes. Free
/// it with [`sprig_image_free`].
#[repr(C)]
#[derive(Debug)]
pub struct SprigImage {
    pub width: u32,
    pub height: u32,
    pub pixels: *mut u8,
    pub len: usize,
}

/// Draws the last frame with Sprig's CPU reference renderer, at the last update's scale, into a new image at
/// `out`: what every GPU backend is checked against.
///
/// # Safety
///
/// `doc` is null or a live document; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_render_cpu(doc: *mut SprigDocument, out: *mut SprigImage) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, and `out` null or writable.
    unsafe {
        with_status(doc, |d| {
            if out.is_null() {
                return Err(Fail::null("out"));
            }
            let scale = d.scale;
            let (frame, engine) = d.doc.current_with_engine().ok_or_else(not_updated)?;
            let image = sprig::paint::cpu::render(&frame.display_list.scaled(scale), engine);
            let pixels = Box::into_raw(image.pixels.into_boxed_slice());
            put(
                out,
                SprigImage {
                    width: image.width,
                    height: image.height,
                    pixels: pixels.cast::<u8>(),
                    len: pixels.len(),
                },
            );
            Ok(())
        })
    }
}

/// Frees an image's pixels and empties it. Null, or an empty image, does nothing.
///
/// # Safety
///
/// `image` is null or an image from [`sprig_document_render_cpu`], not freed before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_image_free(image: *mut SprigImage) {
    status(|| {
        // SAFETY: the caller promises `image` is null or a live image; `as_mut` turns null into `None`.
        let Some(image) = (unsafe { image.as_mut() }) else {
            return Ok(());
        };
        if !image.pixels.is_null() {
            let slice = std::ptr::slice_from_raw_parts_mut(image.pixels, image.len);
            // SAFETY: the pixels came from `Box::into_raw` of a boxed slice of `len` bytes, freed only here.
            drop(unsafe { Box::from_raw(slice) });
        }
        *image = SprigImage {
            width: 0,
            height: 0,
            pixels: std::ptr::null_mut(),
            len: 0,
        };
        Ok(())
    });
}
