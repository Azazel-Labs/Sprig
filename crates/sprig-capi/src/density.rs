//! Screen density: how many CSS pixels make an inch on the glass of a document's screen, the input distances
//! that follow it, and a screen's size from its monitor's EDID.

use sprig::{DensitySource, InputDistances, ScreenDensity};

use crate::document::SprigDocument;
use crate::ffi::{Fail, SprigStatus, with, with_status};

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
