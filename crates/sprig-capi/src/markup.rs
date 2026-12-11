//! Reading and driving markup from a C host: values, attributes, text, scrolling and component themes.
//! These calls share the document used by immediate mode. Change markup outside its owned root.

use crate::document::{SprigDocument, SprigNode, handle_of};
use crate::ffi::{Fail, SprigStatus, SprigStr, keep, put, utf8, with, with_status};
use crate::immediate_widgets::finite;
use sprig::dom::NodeKind;
use std::ffi::c_char;

/// Sets a field or control's value (including textarea, slider and select), returning whether it changed.
/// Unlike changing a value attribute, this changes the live edited value. A non-value node is an error.
///
/// # Safety
/// `doc` is null or live and exclusively used; `text` is readable for `len` bytes (or `SPRIG_NUL`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_value(
    doc: *mut SprigDocument,
    node: SprigNode,
    text: *const c_char,
    len: usize,
) -> bool {
    // SAFETY: the caller provides a live handle and readable string.
    unsafe {
        with(doc, false, |d| {
            let n = d.node(node)?;
            let text = utf8(text, len, "value")?;
            if d.doc.value(n).is_none() {
                return Err(Fail::range("node has no editable value"));
            }
            Ok(d.doc.set_value(n, text))
        })
    }
}

/// Reads an element's attribute. A null result pointer means absent; an empty attribute has a nonnull
/// pointer and length zero. The result lasts until the next call on the document.
///
/// # Safety
/// `doc` is null or live and exclusively used; `name` is readable for `len` bytes (or `SPRIG_NUL`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_attr(
    doc: *mut SprigDocument,
    node: SprigNode,
    name: *const c_char,
    len: usize,
) -> SprigStr {
    // SAFETY: the caller provides a live handle and readable string.
    unsafe {
        with(doc, SprigStr::EMPTY, |d| {
            let n = d.node(node)?;
            let name = utf8(name, len, "attribute name")?;
            let element = d
                .doc
                .tree()
                .element(n)
                .ok_or_else(|| Fail::range("node is not an element"))?;
            let attr = d.doc.atoms().get(name).and_then(|name| element.attr(name));
            Ok(attr.map_or(SprigStr::EMPTY, |a| keep(&mut d.out, &a.value)))
        })
    }
}

/// Concatenates a node's descendant text in document order (including the node itself if it is text).
/// Does not serialize tags or read a field's edited value; use sprig_document_value for that.
/// The result lasts until the next call on the document.
///
/// # Safety
/// `doc` is null or a live document exclusively used during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_text_content(doc: *mut SprigDocument, node: SprigNode) -> SprigStr {
    // SAFETY: the caller provides a live, exclusively used document.
    unsafe {
        with(doc, SprigStr::EMPTY, |d| {
            let mut stack = vec![d.node(node)?];
            let mut text = String::new();
            while let Some(n) = stack.pop() {
                if let Some(node) = d.doc.tree().get(n) {
                    if let NodeKind::Text(t) = &node.kind {
                        text.push_str(t);
                    }
                    let start = stack.len();
                    stack.extend(d.doc.tree().children(n));
                    stack[start..].reverse();
                }
            }
            Ok(keep(&mut d.out, &text))
        })
    }
}

/// Installs the shared component theme and a flavor: base, editor, editor-light, app, app-dark or hud.
/// Markup using the component classes can share the immediate-mode UI's styling.
///
/// # Safety
/// `doc` is null or live and exclusively used; `name` is readable for `len` bytes (or `SPRIG_NUL`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_theme(
    doc: *mut SprigDocument,
    name: *const c_char,
    len: usize,
) -> SprigStatus {
    // SAFETY: the caller provides a live handle and readable string.
    unsafe {
        with_status(doc, |d| {
            let name = utf8(name, len, "theme")?;
            let flavor = sprig::im::Flavor::from_name(name).ok_or_else(|| Fail::range("unknown component theme"))?;
            sprig::im::set_flavor(&mut d.doc, flavor);
            Ok(())
        })
    }
}

/// Scrolls a laid-out container to a target-pixel offset, clamped to its scroll range. Returns whether it
/// changed. Update before the first call and after any change, as with other document edits.
///
/// # Safety
/// `doc` is null or a live document exclusively used during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_scroll_to(doc: *mut SprigDocument, node: SprigNode, x: f32, y: f32) -> bool {
    // SAFETY: the caller provides a live, exclusively used document.
    unsafe {
        with(doc, false, |d| {
            finite(x)?;
            finite(y)?;
            let n = d.node(node)?;
            Ok(d.doc.scroll_to(n, d.css(x, y)))
        })
    }
}

/// Reads a node's scroll offset in target pixels. `x` and `y` must be writable.
///
/// # Safety
/// `doc` is null or live and exclusively used; output pointers are null or writable floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_scroll_offset(
    doc: *mut SprigDocument,
    node: SprigNode,
    x: *mut f32,
    y: *mut f32,
) -> SprigStatus {
    // SAFETY: the caller provides a live handle and writable outputs.
    unsafe {
        with_status(doc, |d| {
            let n = d.node(node)?;
            if x.is_null() || y.is_null() {
                return Err(Fail::null("scroll output"));
            }
            let (a, b) = d.doc.scroll_offset(n);
            put(x, a * d.scale);
            put(y, b * d.scale);
            Ok(())
        })
    }
}

/// Hit tests the last updated frame at a position in target pixels; zero means no element.
///
/// # Safety
/// `doc` is null or a live document exclusively used during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_hit_test(doc: *mut SprigDocument, x: f32, y: f32) -> SprigNode {
    // SAFETY: the caller provides a live, exclusively used document.
    unsafe {
        with(doc, 0, |d| {
            finite(x)?;
            finite(y)?;
            let (x, y) = d.css(x, y);
            Ok(d.doc.hit_test(x, y).map_or(0, handle_of))
        })
    }
}
