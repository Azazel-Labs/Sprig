//! Named effects for markup and immediate-mode HTML islands, including effects authored in C or C++.
//! Callbacks must be deterministic and thread-safe: they can run on any thread, concurrently, and more
//! than once per frame (including CPU rendering). They may call sprig_fx_* during paint, but must not
//! re-enter document/core functions, retain borrowed arguments, throw exceptions or longjmp across Rust.

use std::ffi::c_char;
use std::ffi::c_void;

use crate::document::{SprigDocument, SprigNode, SprigRect};
use crate::effect_shapes::{SprigFx, color, finite, pack};
use crate::ffi::{Fail, SPRIG_OK, SprigStatus, SprigStr, utf8, with, with_status};
use crate::immediate_widgets::{slice, string};
use sprig::fx::effect::{Effect, Frame, Inputs, Param, Value};

/// Unitless number parameter.
pub const SPRIG_EFFECT_NUMBER: u32 = 0;
/// CSS length parameter, resolved to page CSS pixels.
pub const SPRIG_EFFECT_LENGTH: u32 = 1;
/// CSS color parameter, resolved to straight-alpha RGBA8 with red in the low byte.
pub const SPRIG_EFFECT_COLOR: u32 = 2;

/// One resolved input, in registration order. Only the member selected by the parameter kind is used.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SprigEffectValue {
    pub number: f32,
    pub color: u32,
}

/// A typed CSS input. Effect "orbit" with parameter "speed" reads --orbit-speed, including transitions.
/// Names and defaults are copied on registration; names must be distinct ASCII identifiers.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigEffectParam {
    pub name: SprigStr,
    pub kind: u32,
    pub default_value: SprigEffectValue,
}

/// Sets a host override for one element's effect input. It takes precedence over CSS and its transitions,
/// without inheriting to children. Lengths are CSS pixels, colors are straight RGBA8 (red in the low byte).
/// `kind` must match the registered parameter. An invalid input leaves the document untouched.
/// Replacing/unregistering an effect clears its overrides. Live reload keeps compatible overrides by element.
/// # Safety
/// `doc` is live and exclusive; the string views are readable for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_effect_input(
    doc: *mut SprigDocument,
    node: SprigNode,
    effect: SprigStr,
    param: SprigStr,
    kind: u32,
    value: SprigEffectValue,
) -> SprigStatus {
    // SAFETY: the caller lends the document and readable string views for this call.
    unsafe {
        with_status(doc, |d| {
            let node = d.node(node)?;
            let effect = string(effect)?;
            let param = string(param)?;
            let p = d
                .doc
                .effects()
                .get(effect)
                .and_then(|e| e.params().iter().find(|p| &*p.name == param))
                .ok_or_else(|| Fail::range("unknown effect or parameter"))?;
            let expected = match p.kind {
                sprig::fx::effect::Kind::Number => SPRIG_EFFECT_NUMBER,
                sprig::fx::effect::Kind::Length => SPRIG_EFFECT_LENGTH,
                sprig::fx::effect::Kind::Color => SPRIG_EFFECT_COLOR,
            };
            if kind != expected {
                return Err(Fail::range("effect input kind does not match registration"));
            }
            let value = if kind == SPRIG_EFFECT_COLOR {
                Value::Color(color(value.color))
            } else {
                Value::Number(value.number)
            };
            d.doc
                .set_effect_input(node, effect, param, Some(value))
                .map_err(|e| Fail::range(e.to_string()))?;
            Ok(())
        })
    }
}

/// Clears a host override, restoring the current CSS input or default at the next update.
/// # Safety
/// `doc` is live and exclusive; the string views are readable for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_clear_effect_input(
    doc: *mut SprigDocument,
    node: SprigNode,
    effect: SprigStr,
    param: SprigStr,
) -> SprigStatus {
    // SAFETY: the caller lends the document and readable string views for this call.
    unsafe {
        with_status(doc, |d| {
            let node = d.node(node)?;
            d.doc
                .set_effect_input(node, string(effect)?, string(param)?, None)
                .map_err(|e| Fail::range(e.to_string()))?;
            Ok(())
        })
    }
}

/// Borrowed paint inputs. Rect and radii are in page CSS pixels; draw using the rect's origin.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigEffectFrame {
    pub rect: SprigRect,
    /// Top-left, top-right, bottom-right, bottom-left circular radii.
    pub radii: [f32; 4],
    pub time: f64,
    pub seed: u32,
    pub inputs: *const SprigEffectValue,
    pub input_count: usize,
}

/// Maximum distance past the element's border box the effect draws, in CSS pixels, including glow.
/// Must return a finite nonnegative value. Inputs are borrowed only until this callback returns.
pub type SprigEffectReach =
    Option<unsafe extern "C" fn(inputs: *const SprigEffectValue, count: usize, data: *mut c_void) -> f32>;
/// Builds shapes and returns SPRIG_OK on success. Arguments are borrowed only for this callback.
pub type SprigEffectPaint =
    Option<unsafe extern "C" fn(fx: *mut SprigFx, frame: *const SprigEffectFrame, data: *mut c_void) -> SprigStatus>;
/// Optional final release of host data. Called once when the last registration/frame reference dies,
/// possibly on another thread, after all callbacks using it have returned. Never unwind through Rust.
pub type SprigEffectRelease = Option<unsafe extern "C" fn(data: *mut c_void)>;

struct ForeignEffect {
    params: Vec<Param>,
    reach: unsafe extern "C" fn(*const SprigEffectValue, usize, *mut c_void) -> f32,
    paint: unsafe extern "C" fn(*mut SprigFx, *const SprigEffectFrame, *mut c_void) -> SprigStatus,
    release: SprigEffectRelease,
    data: *mut c_void,
}

// SAFETY: registration requires callbacks and host data to support concurrent access from arbitrary threads,
// and keeps the data alive until Drop, after the final Arc reference and its callbacks are gone.
unsafe impl Send for ForeignEffect {}
// SAFETY: the same registration contract explicitly requires concurrent, thread-safe callbacks and data.
unsafe impl Sync for ForeignEffect {}

impl Drop for ForeignEffect {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            // SAFETY: host transfers one final-release obligation for this registration; Drop runs once.
            unsafe { release(self.data) };
        }
    }
}

fn values(inputs: &Inputs<'_>) -> Vec<SprigEffectValue> {
    inputs
        .values()
        .iter()
        .map(|v| match v {
            Value::Number(n) => SprigEffectValue { number: *n, color: 0 },
            Value::Color(c) => SprigEffectValue {
                number: 0.0,
                color: pack(*c),
            },
        })
        .collect()
}

impl Effect for ForeignEffect {
    fn params(&self) -> Vec<Param> {
        self.params.clone()
    }
    fn reach(&self, inputs: &Inputs<'_>) -> f32 {
        let inputs = values(inputs);
        // SAFETY: registration promises a live, thread-safe callback; the inputs last until it returns.
        let reach = unsafe { (self.reach)(inputs.as_ptr(), inputs.len(), self.data) };
        assert!(
            reach.is_finite() && reach >= 0.0,
            "custom effect reach must be finite and nonnegative"
        );
        reach
    }
    fn paint(&self, fx: &mut sprig::fx::Fx, frame: &Frame<'_>) {
        let inputs = values(&frame.inputs);
        let r = frame.shape.rect;
        let frame = SprigEffectFrame {
            rect: SprigRect {
                x: r.x,
                y: r.y,
                width: r.w,
                height: r.h,
            },
            radii: frame.shape.radii,
            time: frame.time,
            seed: frame.seed,
            inputs: inputs.as_ptr(),
            input_count: inputs.len(),
        };
        let mut builder = SprigFx {
            raw: fx,
            error: SPRIG_OK,
        };
        // SAFETY: the callback borrows this frame and builder synchronously, under the registration contract.
        let status = unsafe { (self.paint)(&mut builder, &frame, self.data) };
        assert!(
            status == SPRIG_OK && builder.error == SPRIG_OK,
            "custom effect paint failed (callback status {status}, shape status {})",
            builder.error
        );
    }
}

fn identifier(name: &str) -> bool {
    let mut chars = name.bytes();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_' || c == b'-')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// Registers a host-authored effect under an ASCII identifier, replacing any previous registration.
/// Both reach and paint are required. Params and their names are copied. After successful registration,
/// data belongs to this registration until release; a rejected registration does not call release.
/// If release is null, the host must keep data alive until every document/core/frame referencing it is freed.
/// Registrations survive live-reload state transfer. Unregistering does not invalidate outstanding frames.
///
/// Invalid callback results or failed shape calls poison the invoking document/core and return
/// SPRIG_ERROR_PANIC from that outer C call; no panic unwinds through the host callback.
///
/// # Safety
/// doc is null or live and exclusive. Name and params are readable for their lengths. Callbacks and data
/// remain live until release and obey this module's deterministic, concurrent, thread-safe callback contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_register_effect(
    doc: *mut SprigDocument,
    name: SprigStr,
    params: *const SprigEffectParam,
    count: usize,
    reach: SprigEffectReach,
    paint: SprigEffectPaint,
    release: SprigEffectRelease,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: caller supplies the exclusive document, readable definitions and callbacks described above.
    unsafe {
        with_status(doc, |d| {
            let name = string(name)?;
            if !identifier(name) || name.eq_ignore_ascii_case("none") {
                return Err(Fail::range("invalid effect name"));
            }
            let reach = reach.ok_or_else(|| Fail::null("effect reach callback"))?;
            let paint = paint.ok_or_else(|| Fail::null("effect paint callback"))?;
            let mut owned: Vec<Param> = Vec::with_capacity(count.min(1024));
            for p in slice(params, count)? {
                let name = string(p.name)?;
                if !identifier(name) || owned.iter().any(|p| p.name.as_ref() == name) {
                    return Err(Fail::range("invalid or duplicate effect parameter name"));
                }
                let param = match p.kind {
                    SPRIG_EFFECT_NUMBER | SPRIG_EFFECT_LENGTH => {
                        finite(p.default_value.number)?;
                        if p.kind == SPRIG_EFFECT_LENGTH {
                            Param::length(name, p.default_value.number)
                        } else {
                            Param::number(name, p.default_value.number)
                        }
                    }
                    SPRIG_EFFECT_COLOR => Param::color(name, color(p.default_value.color)),
                    _ => return Err(Fail::range("unknown effect parameter kind")),
                };
                owned.push(param);
            }
            d.doc.register_effect(
                name,
                ForeignEffect {
                    params: owned,
                    reach,
                    paint,
                    release,
                    data,
                },
            );
            Ok(())
        })
    }
}

/// Registers Sprig's lightning under `name`, replacing any effect registered there before. An element
/// styled `effect: name` draws it. Its custom properties start with `--name-`: color, core, arcs, strikes,
/// rate, reach, span, aura, width, glow and brightness. For example, register "lightning", then use
/// `effect: lightning; --lightning-color: gold; --lightning-reach: 8px`.
///
/// Call before updating the page. The CPU renderer handles it; a GPU host must replay SPRIG_ITEM_EFFECT
/// with the effect shader and sprig_core_effect_place. Registration survives live-reload state transfer.
///
/// # Safety
/// `doc` is null or live and exclusively used; `name` is readable for `len` bytes (or `SPRIG_NUL`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_register_lightning(
    doc: *mut SprigDocument,
    name: *const c_char,
    len: usize,
) -> SprigStatus {
    // SAFETY: the caller provides an exclusive document and readable name.
    unsafe {
        with_status(doc, |d| {
            let name = utf8(name, len, "effect name")?;
            if !identifier(name) || name.eq_ignore_ascii_case("none") {
                return Err(Fail::range("invalid effect name"));
            }
            d.doc.register_effect(name, sprig::fx::lightning::Lightning::default());
            Ok(())
        })
    }
}

/// Removes the named effect, returning whether it was registered. Update the page afterwards.
///
/// # Safety
/// `doc` is null or live and exclusively used; `name` is readable for `len` bytes (or `SPRIG_NUL`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_unregister_effect(
    doc: *mut SprigDocument,
    name: *const c_char,
    len: usize,
) -> bool {
    // SAFETY: the caller provides an exclusive document and readable name.
    unsafe {
        with(doc, false, |d| {
            Ok(d.doc.unregister_effect(utf8(name, len, "effect name")?))
        })
    }
}
