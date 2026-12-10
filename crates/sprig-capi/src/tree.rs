//! Building a page without markup, and walking it: elements and text made, moved and removed, templates copied
//! in, and a node's parent, children and tag.
//!
//! Every edit is taken in by the next `sprig_document_update`. A node's handle stays its own until it's removed;
//! a removed node's handle (and its subtree's) then names nothing, and calls given it fail with
//! [`SPRIG_ERROR_RANGE`](crate::ffi::SPRIG_ERROR_RANGE).

use std::ffi::c_char;

use sprig::dom::NodeKind;
use sprig::{EditError, NodeId};

use crate::document::{SPRIG_NO_NODE, SprigDocument, SprigNode, handle_of};
use crate::ffi::{Fail, SPRIG_ERROR_STATE, SprigStatus, SprigStr, keep, put, utf8, with, with_status};

/// An attribute for [`sprig_document_create_element`]: its name and value, each as many bytes as its length says
/// (or up to its first NUL byte, for [`SPRIG_NUL`](crate::ffi::SPRIG_NUL)).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigAttr {
    pub name: *const c_char,
    pub name_len: usize,
    pub value: *const c_char,
    pub value_len: usize,
}

/// Markup parsed once by [`sprig_document_template`], to copy into the page with
/// [`sprig_document_insert_template`]: 0 for none.
pub type SprigTemplate = u64;

/// No template.
pub const SPRIG_NO_TEMPLATE: SprigTemplate = 0;

/// Why an edit was refused, as a failure.
fn refused(e: EditError) -> Fail {
    match e {
        EditError::Stale => Fail::range(e.to_string()),
        _ => Fail::new(SPRIG_ERROR_STATE, e.to_string()),
    }
}

impl SprigDocument {
    /// The parent and the child to insert before that `parent` and `before` stand for ([`SPRIG_NO_NODE`] for
    /// `before`: after the last child).
    fn place(&self, parent: SprigNode, before: SprigNode) -> Result<(NodeId, Option<NodeId>), Fail> {
        let before = if before == SPRIG_NO_NODE {
            None
        } else {
            Some(self.node(before)?)
        };
        Ok((self.node(parent)?, before))
    }

    /// The template `t` stands for.
    fn template_of(&self, t: SprigTemplate) -> Result<sprig::Template, Fail> {
        self.templates
            .iter()
            .copied()
            .find(|x| x.node().to_bits() == t)
            .ok_or_else(|| Fail::range(format!("{t:#x} isn't a template of this document")))
    }

    /// A link `node` has to another, by `step`.
    fn step(&self, node: SprigNode, step: impl Fn(&sprig::dom::Node) -> Option<NodeId>) -> Result<SprigNode, Fail> {
        let n = self.node(node)?;
        Ok(self.doc.tree().get(n).and_then(step).map_or(SPRIG_NO_NODE, handle_of))
    }
}

/// The page's `<body>`, where what's built goes, or [`SPRIG_NO_NODE`] when it has none.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_body(doc: *mut SprigDocument) -> SprigNode {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, SPRIG_NO_NODE, |d| {
            Ok(d.doc.body().map_or(SPRIG_NO_NODE, handle_of))
        })
    }
}

/// Makes an element `tag` with the `count` attributes at `attrs`, puts it into `parent` before its child `before`
/// ([`SPRIG_NO_NODE`]: after its last child), and returns it; [`SPRIG_NO_NODE`] when it fails. Nothing is
/// parsed, and what's made is what [`sprig_document_insert_html`] makes of the same element: an `input` is a text
/// field. Names are lowercased.
///
/// # Safety
///
/// `doc` is null or a live document; `tag` points to `len` readable bytes; `attrs` points to `count` readable
/// attributes (it may be null when `count` is 0), each pointing to readable strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_create_element(
    doc: *mut SprigDocument,
    parent: SprigNode,
    before: SprigNode,
    tag: *const c_char,
    len: usize,
    attrs: *const SprigAttr,
    count: usize,
) -> SprigNode {
    // SAFETY: the caller promises `doc` is null or live, and the strings and attributes readable.
    unsafe {
        with(doc, SPRIG_NO_NODE, |d| {
            let tag = utf8(tag, len, "tag")?;
            let attrs = if count == 0 {
                &[][..]
            } else if attrs.is_null() {
                return Err(Fail::null("attrs"));
            } else {
                std::slice::from_raw_parts(attrs, count)
            };
            let mut pairs = Vec::with_capacity(attrs.len());
            for a in attrs {
                pairs.push((
                    utf8(a.name, a.name_len, "attribute name")?,
                    utf8(a.value, a.value_len, "attribute value")?,
                ));
            }
            let (parent, before) = d.place(parent, before)?;
            let n = d.doc.create_element(parent, before, tag, &pairs).map_err(refused)?;
            Ok(handle_of(n))
        })
    }
}

/// Makes a text node of `text`, puts it into `parent` before its child `before` ([`SPRIG_NO_NODE`]: after its last
/// child), and returns it; [`SPRIG_NO_NODE`] when it fails.
///
/// # Safety
///
/// `doc` is null or a live document; `text` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_create_text(
    doc: *mut SprigDocument,
    parent: SprigNode,
    before: SprigNode,
    text: *const c_char,
    len: usize,
) -> SprigNode {
    // SAFETY: the caller promises `doc` is null or live, and the string readable.
    unsafe {
        with(doc, SPRIG_NO_NODE, |d| {
            let text = utf8(text, len, "text")?;
            let (parent, before) = d.place(parent, before)?;
            let n = d.doc.create_text(parent, before, text).map_err(refused)?;
            Ok(handle_of(n))
        })
    }
}

/// Parses `html` and puts what it makes into `parent` before its child `before` ([`SPRIG_NO_NODE`]: after its last
/// child). Writes how many top-level nodes it made to `count`, and the first `cap` of them, in order, to `out`.
/// Markup errors are reported with the page's diagnostics; a `<style>` or `<link>` in it is reported and not
/// applied (add style sheets with `sprig_document_set_stylesheet`).
///
/// # Safety
///
/// `doc` is null or a live document; `html` points to `len` readable bytes; `out` is null or has room for `cap`
/// nodes; `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_insert_html(
    doc: *mut SprigDocument,
    parent: SprigNode,
    before: SprigNode,
    html: *const c_char,
    len: usize,
    out: *mut SprigNode,
    cap: usize,
    count: *mut usize,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live, the string readable, and `out` and `count` null or
    // writable for as many as they say.
    unsafe {
        with_status(doc, |d| {
            let html = utf8(html, len, "html")?;
            let (parent, before) = d.place(parent, before)?;
            let made = d.doc.insert_html(parent, before, html).map_err(refused)?;
            if !out.is_null() {
                for (i, &n) in made.iter().take(cap).enumerate() {
                    *out.add(i) = handle_of(n);
                }
            }
            put(count, made.len());
            Ok(())
        })
    }
}

/// Moves `node` and its subtree into `parent` before its child `before` ([`SPRIG_NO_NODE`]: after its last
/// child). It keeps its interaction state, and the users' pointers, presses and focus stay on what they were on.
/// Fails with [`SPRIG_ERROR_STATE`] for a move under itself, of the document node, or into a text node.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_move(
    doc: *mut SprigDocument,
    node: SprigNode,
    parent: SprigNode,
    before: SprigNode,
) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with_status(doc, |d| {
            let n = d.node(node)?;
            let (parent, before) = d.place(parent, before)?;
            d.doc.move_node(n, parent, before).map_err(refused)
        })
    }
}

/// Removes `node` and its subtree from the page. Their handles name nothing after.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_remove(doc: *mut SprigDocument, node: SprigNode) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with_status(doc, |d| {
            let n = d.node(node)?;
            d.doc.remove(n).map_err(refused)
        })
    }
}

/// Puts a copy of `node` and its subtree into `parent` before its child `before` ([`SPRIG_NO_NODE`]: after its last
/// child), without any user's interaction state, and returns it; [`SPRIG_NO_NODE`] when it fails.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_insert_clone(
    doc: *mut SprigDocument,
    node: SprigNode,
    parent: SprigNode,
    before: SprigNode,
) -> SprigNode {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, SPRIG_NO_NODE, |d| {
            let n = d.node(node)?;
            let (parent, before) = d.place(parent, before)?;
            Ok(handle_of(d.doc.insert_clone(parent, before, n).map_err(refused)?))
        })
    }
}

/// Parses `html`, which makes exactly one element, once, to copy into the page with
/// [`sprig_document_insert_template`] as often as wanted with no parsing. Returns [`SPRIG_NO_TEMPLATE`] when it
/// fails ([`SPRIG_ERROR_STATE`] unless it makes one element). Free it with [`sprig_document_drop_template`].
///
/// # Safety
///
/// `doc` is null or a live document; `html` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_template(
    doc: *mut SprigDocument,
    html: *const c_char,
    len: usize,
) -> SprigTemplate {
    // SAFETY: the caller promises `doc` is null or live, and the string readable.
    unsafe {
        with(doc, SPRIG_NO_TEMPLATE, |d| {
            let html = utf8(html, len, "html")?;
            let t = d.doc.template(html).map_err(refused)?;
            d.templates.push(t);
            Ok(t.node().to_bits())
        })
    }
}

/// Puts a copy of template `source` into `parent` before its child `before` ([`SPRIG_NO_NODE`]: after its last child),
/// and returns it; [`SPRIG_NO_NODE`] when it fails.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_insert_template(
    doc: *mut SprigDocument,
    source: SprigTemplate,
    parent: SprigNode,
    before: SprigNode,
) -> SprigNode {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, SPRIG_NO_NODE, |d| {
            let t = d.template_of(source)?;
            let (parent, before) = d.place(parent, before)?;
            Ok(handle_of(d.doc.insert_template(parent, before, &t).map_err(refused)?))
        })
    }
}

/// Frees template `source`. Copies of it already in the page stay.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_drop_template(doc: *mut SprigDocument, source: SprigTemplate) -> SprigStatus {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with_status(doc, |d| {
            let t = d.template_of(source)?;
            d.templates.retain(|&x| x != t);
            d.doc.drop_template(t);
            Ok(())
        })
    }
}

/// The node `node` is in, or [`SPRIG_NO_NODE`] for the document node (and when it fails).
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_parent(doc: *mut SprigDocument, node: SprigNode) -> SprigNode {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe { with(doc, SPRIG_NO_NODE, |d| d.step(node, |n| n.parent())) }
}

/// The first node in `node`, or [`SPRIG_NO_NODE`] when it has none.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_first_child(doc: *mut SprigDocument, node: SprigNode) -> SprigNode {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe { with(doc, SPRIG_NO_NODE, |d| d.step(node, |n| n.first_child())) }
}

/// The node after `node` in its parent, or [`SPRIG_NO_NODE`] when it's the last.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_next_sibling(doc: *mut SprigDocument, node: SprigNode) -> SprigNode {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe { with(doc, SPRIG_NO_NODE, |d| d.step(node, |n| n.next_sibling())) }
}

/// An element's tag name, lowercase (`div`); empty for a text node or the document node. Valid until the next
/// call on the document.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_tag(doc: *mut SprigDocument, node: SprigNode) -> SprigStr {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, SprigStr::EMPTY, |d| {
            let n = d.node(node)?;
            let SprigDocument { doc, out, .. } = d;
            let name = match doc.tree().get(n).map(|x| &x.kind) {
                Some(NodeKind::Element(e)) => doc.atoms().name(e.tag),
                _ => "",
            };
            Ok(keep(out, name))
        })
    }
}
