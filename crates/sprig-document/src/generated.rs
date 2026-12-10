//! Generated boxes: the `::before` and `::after` an element's style gives it, made nodes of their own so layout,
//! paint and hit testing take them as they take any element. They're in the tree as the element's
//! [`Tree::generated`] boxes, never among its children, so the document's structure doesn't have them.

use super::*;
use edit::Splices;
use sprig_dom::Element;
use sprig_style::StyleChange;
use sprig_style::computed::{Content, ContentPart};

/// The tags generated boxes have, `::before` then `::after`.
const TAGS: [&str; 2] = ["::before", "::after"];

/// What making generated boxes changed, for an update to take in. A fresh frame needs none of it.
pub(crate) struct Changed<'a> {
    pub splices: &'a mut Splices,
    /// Generated boxes whose style changed in place.
    pub changes: &'a mut Vec<StyleChange>,
    /// Their texts that changed.
    pub texts: &'a mut Vec<NodeId>,
}

/// Makes, restyles or removes generated boxes so each element has those its style gives it: of the elements the
/// cascade styled with some since last time ([`Styles::generated`]), and of `restyled`, which may have lost
/// theirs. A fresh frame passes every element with generated boxes as `restyled`.
pub(crate) fn sync(
    tree: &mut Tree,
    atoms: &mut Atoms,
    styles: &mut Styles,
    restyled: &[NodeId],
    mut changed: Option<Changed<'_>>,
) {
    if styles.generated.is_empty() && !tree.has_generated() {
        return;
    }
    let mut owners = std::mem::take(&mut styles.generated);
    owners.extend(restyled.iter().filter(|&&n| tree.generated(n) != [None, None]));
    owners.sort_unstable();
    owners.dedup();
    for &owner in &owners {
        if tree.get(owner).is_none() {
            continue;
        }
        let generated = styles.get(owner).and_then(|s| s.generated.clone());
        for (which, tag) in TAGS.iter().enumerate() {
            let want = generated.as_deref().and_then(|g| {
                if which == 0 {
                    g.before.as_ref()
                } else {
                    g.after.as_ref()
                }
            });
            let have = tree.generated(owner)[which];
            let text = want.map(|s| content_text(tree, atoms, owner, &s.content));
            // One whose text appears or goes away is made again; otherwise it's restyled and retexted in place.
            if let (Some(n), Some(text)) = (have, &text) {
                let first = tree.node(n).first_child();
                if first.is_some() == !text.is_empty() {
                    let style = want.expect("a style with the text");
                    let (differs, layout, recolor) = styles.set_own(n, style);
                    if let Some(c) = changed.as_mut().filter(|_| differs) {
                        c.changes.push(StyleChange {
                            node: n,
                            layout,
                            recolor,
                        });
                    }
                    if let Some(t) = first
                        && let Some(NodeKind::Text(old)) = tree.get_mut(t).map(|t| &mut t.kind)
                        && old.as_str() != text.as_str()
                    {
                        *old = text.as_str().into();
                        if let Some(c) = changed.as_mut() {
                            c.texts.push(t);
                        }
                    }
                    continue;
                }
            }
            if let Some(n) = have {
                for d in tree.descendants(n) {
                    styles.forget(d);
                    if let Some(c) = changed.as_mut() {
                        c.splices.removed.push(d);
                    }
                }
                tree.remove(n);
                if let Some(c) = changed.as_mut() {
                    c.splices.parent(owner);
                }
            }
            if let (Some(style), Some(text)) = (want, text) {
                let e = tree.create(NodeKind::Element(Element::new(atoms.intern(tag))), Span::default());
                if !text.is_empty() {
                    let t = tree.create(NodeKind::Text(text.as_str().into()), Span::default());
                    tree.append(e, t);
                }
                tree.set_generated(owner, which, e);
                styles.set_own(e, style);
                if let Some(c) = changed.as_mut() {
                    c.splices.parent(owner);
                }
            }
        }
    }
    owners.clear();
    styles.generated = owners;
}

/// The text `content` makes for element `owner`: its strings, and the attributes it names (nothing for one the
/// element doesn't have).
fn content_text(tree: &Tree, atoms: &Atoms, owner: NodeId, content: &Content) -> String {
    let mut out = String::new();
    let Content::Parts(parts) = content else { return out };
    for part in parts.iter() {
        match part {
            ContentPart::Text(s) => out.push_str(s),
            ContentPart::Attr(name) => {
                if let Some(a) = atoms.get(name)
                    && let Some(v) = tree.element(owner).and_then(|e| e.attr(a))
                {
                    out.push_str(&v.value);
                }
            }
        }
    }
    out
}
