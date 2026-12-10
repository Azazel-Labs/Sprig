//! Where popups go, and what an icon part shows: done the same way by every front end.

use sprig_document::{Document, NodeId};

/// Places popup `popup` (a `position: fixed` box, a [`crate::POPUP`] or a [`crate::TOOLTIP`]) with its top-left
/// at `(x, y)` on the page, moved left or up to stay in view; `flip` is how far up it goes instead when it doesn't
/// fit below (its anchor's height). It's moved with a translate, so placing it restyles nothing. A popup not drawn
/// yet has no size to place it by: it's kept hidden (class `sp-placing`) until it's placed again once drawn, so it
/// isn't seen below its anchor and then jump above it. Place it every frame it's open.
pub fn place_popup(doc: &mut Document, popup: NodeId, (x, y): (f32, f32), flip: f32) {
    let drawn = doc.drawn_rect(popup);
    doc.set_class(popup, "sp-placing", drawn.is_none());
    let size = drawn.map_or((0.0, 0.0), |r| (r.w, r.h));
    // A transformed ancestor (a window, a menu's popup) holds a fixed box as the page would: its translate is from
    // where the box lands without it.
    let origin = match (drawn, doc.translate(popup)) {
        (Some(r), Some((tx, ty))) => (r.x - tx, r.y - ty),
        (Some(r), None) => (r.x, r.y),
        _ => transformed_origin(doc, popup),
    };
    let view = doc.current().map_or((f32::INFINITY, f32::INFINITY), |f| {
        (f.viewport.width, f.viewport.height)
    });
    let x = x.min(view.0 - size.0).max(0.0);
    let y = if y + size.1 > view.1 && y - flip - size.1 >= 0.0 {
        y - flip - size.1
    } else {
        y.min(view.1 - size.1).max(0.0)
    };
    doc.set_translate(popup, Some(((x - origin.0).round(), (y - origin.1).round())));
}

/// Where a fixed box with no offsets lands, before it's drawn: at its nearest translated ancestor, or the page's
/// corner.
fn transformed_origin(doc: &Document, node: NodeId) -> (f32, f32) {
    let tree = doc.tree();
    let mut at = tree.get(node).and_then(|n| n.parent());
    while let Some(n) = at {
        if doc.translate(n).is_some() {
            return doc.drawn_rect(n).map_or((0.0, 0.0), |r| (r.x, r.y));
        }
        at = tree.get(n).and_then(|n| n.parent());
    }
    (0.0, 0.0)
}

/// Shows `icon` in icon part `part` (a tool's, a tree row's): a short text, a glyph of the page's font, or the
/// markup of an inline `<svg>` (one of [`crate::icons`], or the app's own), which the theme sizes to the icon and
/// draws in the text's color. Writes nothing when it already shows `icon`, so it can be called every frame.
pub fn set_icon(doc: &mut Document, part: NodeId, icon: &str) {
    let markup = icon.starts_with('<');
    let shown = attr(doc, part, "data-icon");
    if markup {
        if shown == Some(icon) {
            return;
        }
        clear(doc, part);
        _ = doc.insert_html(part, None, icon);
        doc.set_attr(part, "data-icon", Some(icon));
        return;
    }
    if shown.is_some() {
        clear(doc, part);
        doc.set_attr(part, "data-icon", None);
    }
    match doc.tree().node(part).first_child() {
        Some(text) if doc.tree().get(text).and_then(|n| n.text()).is_some() => {
            doc.set_text(text, icon);
        }
        _ => {
            clear(doc, part);
            _ = doc.create_text(part, None, icon);
        }
    }
}

/// Element `node`'s attribute `name`.
fn attr<'d>(doc: &'d Document, node: NodeId, name: &str) -> Option<&'d str> {
    let name = doc.atoms().get(name)?;
    Some(&*doc.tree().element(node)?.attr(name)?.value)
}

fn clear(doc: &mut Document, node: NodeId) {
    while let Some(c) = doc.tree().node(node).first_child() {
        if doc.remove(c).is_err() {
            break;
        }
    }
}
