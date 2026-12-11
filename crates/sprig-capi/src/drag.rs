//! Drags: the system's (files from the desktop, text or a link from another program) coming over the target and
//! dropped on it, and what the document's user dropped, from the system or dragged on the page.

use std::ffi::c_char;

use sprig::{DragData, DragItem, DragKind, Input};

use crate::document::{FAILED, SprigDocument, SprigResponse};
use crate::ffi::{Fail, keep, utf8, with};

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
/// the host's cursor; a drop on one is [`SPRIG_OUTCOME_DROPPED`](crate::document::SPRIG_OUTCOME_DROPPED).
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

/// How many items the document's user dropped since the last update (on the node a
/// [`SPRIG_OUTCOME_DROPPED`](crate::document::SPRIG_OUTCOME_DROPPED) names), from the system or dragged on the
/// page: 0 when nothing was.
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
