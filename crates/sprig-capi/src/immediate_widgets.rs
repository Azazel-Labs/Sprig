//! Immediate-mode widgets: the same components and behavior as `sprig::im`.
//! All string arguments are borrowed UTF-8 views; `SPRIG_NUL` reads a NUL-terminated string.

use crate::ffi::{Fail, SprigStr, handle, utf8};
use crate::immediate::{SprigUi, SprigUiResponse, with_ui};
use crate::strings::SprigString;
use sprig::im::DragSpec;

/// Numeric field sensitivity, bounds (infinity means unbounded), and decimal places (0 to 9).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigDragSpec {
    pub speed: f64,
    pub min: f64,
    pub max: f64,
    pub decimals: u32,
}

impl SprigDragSpec {
    fn get(self) -> Result<DragSpec, Fail> {
        if !self.speed.is_finite()
            || self.speed < 0.0
            || self.min.is_nan()
            || self.max.is_nan()
            || self.min > self.max
            || self.decimals > 9
        {
            return Err(Fail::range("invalid drag speed, bounds, or decimal places"));
        }
        Ok(DragSpec {
            speed: self.speed,
            min: self.min,
            max: self.max,
            decimals: self.decimals as u8,
        })
    }
}

/// Default drag settings: speed 0.01, unbounded, three decimal places.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_ui_drag_defaults() -> SprigDragSpec {
    let s = DragSpec::default();
    SprigDragSpec {
        speed: s.speed,
        min: s.min,
        max: s.max,
        decimals: u32::from(s.decimals),
    }
}

pub(crate) fn finite(value: f32) -> Result<(), Fail> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(Fail::range("a UI number must be finite"))
    }
}

pub(crate) unsafe fn string<'a>(value: SprigStr) -> Result<&'a str, Fail> {
    // SAFETY: callers promise readable string arguments for the duration of the call.
    unsafe { utf8(value.ptr, value.len, "UI text") }
}

pub(crate) unsafe fn value<'a, T>(value: *mut T) -> Result<&'a mut T, Fail> {
    // SAFETY: callers promise a properly aligned, exclusively writable value, or null.
    unsafe { value.as_mut() }.ok_or_else(|| Fail::null("value"))
}

pub(crate) unsafe fn slice<'a, T>(items: *const T, count: usize) -> Result<&'a [T], Fail> {
    if count == 0 {
        return Ok(&[]);
    }
    if items.is_null() {
        return Err(Fail::null("items"));
    }
    if count > isize::MAX as usize / size_of::<T>().max(1) {
        return Err(Fail::range("too many items"));
    }
    // SAFETY: the caller promises count initialized, aligned items; byte size was checked above.
    Ok(unsafe { std::slice::from_raw_parts(items, count) })
}

pub(crate) unsafe fn strings<'a>(items: *const SprigStr, count: usize) -> Result<Vec<&'a str>, Fail> {
    // SAFETY: the caller promises readable items and the string views each contains.
    unsafe { slice(items, count)?.iter().map(|s| string(*s)).collect() }
}

/// A text label.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_text(ui: *mut SprigUi, text: SprigStr) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            Ok(ui.text(string(text)?).into())
        })
    }
}

/// A button; clicked is true when activated.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_button(ui: *mut SprigUi, text: SprigStr) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            Ok(ui.button(string(text)?).into())
        })
    }
}

/// Markup inside the immediate UI, reparsed only when it changes.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_html(ui: *mut SprigUi, text: SprigStr) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            Ok(ui.html(string(text)?).into())
        })
    }
}

/// A checkbox; updates the host boolean from input.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_checkbox(ui: *mut SprigUi, label: SprigStr, current: *mut bool) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            Ok(ui.checkbox(string(label)?, value(current)?).into())
        })
    }
}

/// A toggle; updates the host boolean from input.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_toggle(ui: *mut SprigUi, label: SprigStr, current: *mut bool) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            Ok(ui.toggle(string(label)?, value(current)?).into())
        })
    }
}

/// A radio button that selects choice.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_radio(
    ui: *mut SprigUi,
    label: SprigStr,
    current: *mut i32,
    choice: i32,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            Ok(ui.radio(string(label)?, value(current)?, choice).into())
        })
    }
}

/// A slider with finite, ordered bounds.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_slider(
    ui: *mut SprigUi,
    label: SprigStr,
    current: *mut f32,
    min: f32,
    max: f32,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            finite(min)?;
            finite(max)?;
            let v = value(current)?;
            finite(*v)?;
            if min > max {
                return Err(Fail::range("slider bounds are reversed"));
            }
            Ok(ui.slider(string(label)?, v, min..=max).into())
        })
    }
}

/// A progress bar, clamped to 0 through 1.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_progress(ui: *mut SprigUi, fraction: f32) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            finite(fraction)?;
            Ok(ui.progress(fraction).into())
        })
    }
}

/// Empty vertical space in CSS pixels.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_space(ui: *mut SprigUi, height: f32) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            finite(height)?;
            Ok(ui.space(height).into())
        })
    }
}

/// A separator.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_separator(ui: *mut SprigUi) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe { with_ui(ui, SprigUiResponse::default(), |ui, _error| Ok(ui.separator().into())) }
}

/// A growable UTF-8 field. Read its value after the frame with sprig_string_get.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_input_text(
    ui: *mut SprigUi,
    label: SprigStr,
    text: *mut SprigString,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let text = handle(text)?;
            Ok(ui.input_text(string(label)?, &mut text.value).into())
        })
    }
}

/// A growable UTF-8 field. Read its value after the frame with sprig_string_get.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_search(ui: *mut SprigUi, label: SprigStr, text: *mut SprigString) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let text = handle(text)?;
            Ok(ui.search(string(label)?, &mut text.value).into())
        })
    }
}

/// A numeric field: drag to scrub, click to type.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_drag(
    ui: *mut SprigUi,
    label: SprigStr,
    current: *mut f32,
    spec: SprigDragSpec,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let v = value(current)?;
            finite(*v)?;
            Ok(ui.drag(string(label)?, v, spec.get()?).into())
        })
    }
}

/// A numeric field: drag to scrub, click to type.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_drag_int(
    ui: *mut SprigUi,
    label: SprigStr,
    current: *mut i32,
    spec: SprigDragSpec,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let v = value(current)?;
            Ok(ui.drag_int(string(label)?, v, spec.get()?).into())
        })
    }
}

/// 2 writable floats: a vector of numeric fields.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_vec2(
    ui: *mut SprigUi,
    label: SprigStr,
    current: *mut f32,
    spec: SprigDragSpec,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let v = value(current.cast::<[f32; 2]>())?;
            for x in v.iter() {
                finite(*x)?;
            }
            Ok(ui.vec2(string(label)?, v, spec.get()?).into())
        })
    }
}

/// 3 writable floats: a vector of numeric fields.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_vec3(
    ui: *mut SprigUi,
    label: SprigStr,
    current: *mut f32,
    spec: SprigDragSpec,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let v = value(current.cast::<[f32; 3]>())?;
            for x in v.iter() {
                finite(*x)?;
            }
            Ok(ui.vec3(string(label)?, v, spec.get()?).into())
        })
    }
}

/// 4 writable floats: a vector of numeric fields.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_vec4(
    ui: *mut SprigUi,
    label: SprigStr,
    current: *mut f32,
    spec: SprigDragSpec,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let v = value(current.cast::<[f32; 4]>())?;
            for x in v.iter() {
                finite(*x)?;
            }
            Ok(ui.vec4(string(label)?, v, spec.get()?).into())
        })
    }
}

/// 3 writable floats: a color picker in 0..1 channels.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_color3(ui: *mut SprigUi, label: SprigStr, current: *mut f32) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let v = value(current.cast::<[f32; 3]>())?;
            for x in v.iter() {
                finite(*x)?;
            }
            Ok(ui.color3(string(label)?, v).into())
        })
    }
}

/// 4 writable floats: a color picker in 0..1 channels.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_color(ui: *mut SprigUi, label: SprigStr, current: *mut f32) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let v = value(current.cast::<[f32; 4]>())?;
            for x in v.iter() {
                finite(*x)?;
            }
            Ok(ui.color(string(label)?, v).into())
        })
    }
}

/// A line plot of finite values.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_plot_lines(
    ui: *mut SprigUi,
    label: SprigStr,
    points: *const f32,
    count: usize,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let points = slice(points, count)?;
            for &x in points {
                finite(x)?;
            }
            Ok(ui.plot_lines(string(label)?, points).into())
        })
    }
}

/// Select one item by index; an empty item list is allowed.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_combo(
    ui: *mut SprigUi,
    label: SprigStr,
    current: *mut usize,
    items: *const SprigStr,
    count: usize,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let items = strings(items, count)?;
            let v = value(current)?;
            if !items.is_empty() && *v >= items.len() {
                return Err(Fail::range("selected index is outside the items"));
            }
            Ok(ui.combo(string(label)?, v, &items).into())
        })
    }
}

/// Select one item by index; an empty item list is allowed.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_list_box(
    ui: *mut SprigUi,
    label: SprigStr,
    current: *mut usize,
    items: *const SprigStr,
    count: usize,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let items = strings(items, count)?;
            let v = value(current)?;
            if !items.is_empty() && *v >= items.len() {
                return Err(Fail::range("selected index is outside the items"));
            }
            Ok(ui.list_box(string(label)?, v, &items).into())
        })
    }
}

/// Select one item by index; an empty item list is allowed.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_tabs(
    ui: *mut SprigUi,
    label: SprigStr,
    current: *mut usize,
    items: *const SprigStr,
    count: usize,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            let items = strings(items, count)?;
            let v = value(current)?;
            if !items.is_empty() && *v >= items.len() {
                return Err(Fail::range("selected index is outside the items"));
            }
            Ok(ui.tabs(string(label)?, &items, v).into())
        })
    }
}

/// An option inside a custom combo.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_option(ui: *mut SprigUi, label: SprigStr, selected: bool) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            Ok(ui.option(string(label)?, selected).into())
        })
    }
}

/// A toolbar button.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_tool(ui: *mut SprigUi, label: SprigStr, on: bool) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            Ok(ui.tool(string(label)?, on).into())
        })
    }
}

/// A menu action, with an optional shortcut label.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_menu_item(ui: *mut SprigUi, label: SprigStr, shortcut: SprigStr) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            Ok(ui.menu_item(string(label)?, string(shortcut)?).into())
        })
    }
}

/// A menu action that toggles a boolean.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_menu_check(
    ui: *mut SprigUi,
    label: SprigStr,
    shortcut: SprigStr,
    current: *mut bool,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            Ok(ui.menu_check(string(label)?, string(shortcut)?, value(current)?).into())
        })
    }
}
