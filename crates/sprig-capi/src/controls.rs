//! Form controls: checkboxes and radio buttons checked, and the options selects choose. A text field's, slider's
//! or select's value is [`sprig_document_value`](crate::document::sprig_document_value)'s.

use crate::document::{SPRIG_NO_NODE, SprigDocument, SprigNode, handle_of};
use crate::ffi::with;

/// Whether a checkbox or radio button is checked: 1 when it is, 0 when it isn't, -1 for a node that's neither.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_checked(doc: *mut SprigDocument, node: SprigNode) -> i32 {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, -1, |d| {
            let n = d.node(node)?;
            Ok(d.doc.checked(n).map_or(-1, i32::from))
        })
    }
}

/// Checks or unchecks a checkbox or radio button, as a script would; checking a radio button unchecks the others
/// of its group. Returns whether it changed (false for a node that's neither).
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_checked(doc: *mut SprigDocument, node: SprigNode, checked: bool) -> bool {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, false, |d| {
            let n = d.node(node)?;
            Ok(d.doc.set_checked(n, checked))
        })
    }
}

/// The option a select has chosen (the first, when it's `multiple`): [`SPRIG_NO_NODE`] when it has none, or the
/// node isn't a select.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_selected_option(doc: *mut SprigDocument, node: SprigNode) -> SprigNode {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, SPRIG_NO_NODE, |d| {
            let n = d.node(node)?;
            Ok(d.doc.selected_option(n).map_or(SPRIG_NO_NODE, handle_of))
        })
    }
}

/// Chooses an option of the select it's in, as a script would; in a `multiple` select, adds it to those chosen.
/// Returns whether the choice changed (false for a node that isn't an option of a select).
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_select_option(doc: *mut SprigDocument, option: SprigNode) -> bool {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, false, |d| {
            let n = d.node(option)?;
            Ok(d.doc.select_option(n))
        })
    }
}

/// Whether an option is chosen: 1 when it is, 0 when it isn't, -1 for a node that isn't an option of a select.
/// A `multiple` select's chosen options are those this says 1 for.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_option_selected(doc: *mut SprigDocument, option: SprigNode) -> i32 {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, -1, |d| {
            let n = d.node(option)?;
            Ok(d.doc.option_selected(n).map_or(-1, i32::from))
        })
    }
}

/// Chooses an option (`selected`) or lets it go, as a script setting its `selected` would: each option of a
/// `multiple` select on its own. In another select, choosing one lets the last go, and letting the chosen one go
/// does nothing. Returns whether the choice changed (false for a node that isn't an option of a select).
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_option_selected(
    doc: *mut SprigDocument,
    option: SprigNode,
    selected: bool,
) -> bool {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, false, |d| {
            let n = d.node(option)?;
            Ok(d.doc.set_option_selected(n, selected))
        })
    }
}

/// Whether a select's list of options is open: 1 when it is, 0 when it isn't, -1 for a node that isn't a select.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_is_open(doc: *mut SprigDocument, node: SprigNode) -> i32 {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, -1, |d| {
            let n = d.node(node)?;
            Ok(d.doc.is_open(n).map_or(-1, i32::from))
        })
    }
}
