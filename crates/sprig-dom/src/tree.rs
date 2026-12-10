//! The node arena: nodes live in slots addressed by generational ids, linked as a tree.
//!
//! An id stays valid until its node is removed; after that it resolves to nothing, even when the slot is reused, so a
//! host, a script or a live-reload diff can hold ids without dangling. The tree carries a dirty mask per node, which
//! the pipeline stages read and clear.

use std::num::NonZeroU32;

use crate::atom::Atom;
use crate::diag::Span;
use sprig_hash::{FastMap, Few, Packed, SmallString};

/// A node's address in a [`Tree`]. Its generation is never zero, so an `Option<NodeId>` is no bigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId {
    index: u32,
    generation: NonZeroU32,
}

impl NodeId {
    /// Index of the node's slot: dense, so per-node side tables can be vectors.
    #[inline]
    pub fn index(self) -> usize {
        self.index as usize
    }

    /// The id as one number, never zero: its generation in the high 32 bits and its index in the low, for
    /// handing across a boundary (a C API, a script) and taking back with [`NodeId::from_bits`].
    #[inline]
    pub fn to_bits(self) -> u64 {
        (u64::from(self.generation.get()) << 32) | u64::from(self.index)
    }

    /// The id [`NodeId::to_bits`] made `bits` of, or `None` for zero. Any other number makes an id, which
    /// [`Tree::get`] finds nothing for unless it's a live node's.
    #[inline]
    pub fn from_bits(bits: u64) -> Option<NodeId> {
        Some(NodeId {
            index: bits as u32,
            generation: NonZeroU32::new((bits >> 32) as u32)?,
        })
    }
}

/// Which stages a change invalidated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Dirty(u8);

impl Dirty {
    pub const NONE: Dirty = Dirty(0);
    /// Selectors may match differently, or declarations changed.
    pub const STYLE: Dirty = Dirty(1);
    /// Geometry may have changed.
    pub const LAYOUT: Dirty = Dirty(2);
    /// Pixels may have changed.
    pub const PAINT: Dirty = Dirty(4);
    pub const ALL: Dirty = Dirty(7);

    #[inline]
    pub fn contains(self, other: Dirty) -> bool {
        self.0 & other.0 == other.0
    }

    #[inline]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for Dirty {
    type Output = Dirty;
    fn bitor(self, rhs: Dirty) -> Dirty {
        Dirty(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for Dirty {
    fn bitor_assign(&mut self, rhs: Dirty) {
        self.0 |= rhs.0;
    }
}

/// Interaction state that pseudo-classes read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ElementState(u16);

impl ElementState {
    pub const HOVER: ElementState = ElementState(1);
    pub const ACTIVE: ElementState = ElementState(2);
    pub const FOCUS: ElementState = ElementState(4);
    /// Focused, and to be shown as focused: from the keyboard, or by a script after it (`:focus-visible`).
    pub const FOCUS_VISIBLE: ElementState = ElementState(8);
    /// Focused, or holding the focused element (`:focus-within`).
    pub const FOCUS_WITHIN: ElementState = ElementState(16);
    /// A text field showing its placeholder: it has one, and its value is empty (`:placeholder-shown`).
    pub const PLACEHOLDER_SHOWN: ElementState = ElementState(32);
    /// Being dragged (`:dragging`).
    pub const DRAGGING: ElementState = ElementState(64);
    /// A drop target that takes the drag going on (`:drop`).
    pub const DROP: ElementState = ElementState(128);
    /// The drop target the drag going on would land on now (`:drop(active)`).
    pub const DROP_ACTIVE: ElementState = ElementState(256);
    /// A checkbox or radio button that's checked, or a select's chosen option (`:checked`).
    pub const CHECKED: ElementState = ElementState(512);
    /// A `select` whose list of options is open (`:open`).
    pub const OPEN: ElementState = ElementState(1024);

    #[inline]
    pub fn contains(self, other: ElementState) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn set(&mut self, flag: ElementState, on: bool) {
        if on {
            self.0 |= flag.0;
        } else {
            self.0 &= !flag.0;
        }
    }
}

/// How many users (players, people) a document tells apart: each has their own pointer, hover, press and focus.
pub const USERS: u8 = 8;

/// Which users have each interaction state on an element, one bit per user (user `n`'s is bit `n - 1`), for
/// `:hover-by(n)` and the like. The element's own [`ElementState`] is on while any user's is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct UserStates([u8; 5]);

impl UserStates {
    /// The slot of one of the states users have: hover, active, focus, focus-visible and focus-within.
    fn slot(state: ElementState) -> usize {
        let i = state.0.trailing_zeros() as usize;
        assert!(state.0.count_ones() == 1 && i < 5, "{state:?} isn't one state");
        i
    }

    /// The users who have `state`, a bit each.
    #[inline]
    pub fn get(self, state: ElementState) -> u8 {
        self.0[Self::slot(state)]
    }

    /// Turns `state` on or off for the users in `users` (a bit each).
    pub fn set(&mut self, state: ElementState, users: u8, on: bool) {
        let s = &mut self.0[Self::slot(state)];
        if on {
            *s |= users;
        } else {
            *s &= !users;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attr {
    pub name: Atom,
    pub value: SmallString,
    /// Where the value is in the source (inside the quotes), for diagnostics about it, like a `style` attribute's.
    pub value_span: Span,
}

/// An element's classes: up to six are kept in place, in the room a `Vec` takes, so that a few more set on an
/// element (as a widget library does) cost no allocation.
pub type Classes = Packed<Atom, 6>;

#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub tag: Atom,
    pub id: Option<Atom>,
    pub classes: Classes,
    /// Every attribute, `id` and `class` included, in source order; one is kept in place.
    pub attrs: Few<Attr>,
}

impl Element {
    pub fn new(tag: Atom) -> Element {
        Element {
            tag,
            id: None,
            classes: Packed::Empty,
            attrs: Few::Empty,
        }
    }

    #[inline]
    pub fn attr(&self, name: Atom) -> Option<&Attr> {
        self.attrs.iter().find(|a| a.name == name)
    }

    #[inline]
    pub fn has_class(&self, class: Atom) -> bool {
        self.classes.contains(&class)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    /// The root; there is exactly one.
    Document,
    Element(Element),
    Text(SmallString),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: NodeKind,
    /// Where the node starts in its source (an element's start tag, a text's characters).
    pub span: Span,
    pub dirty: Dirty,
    pub state: ElementState,
    /// Which users have the states in `state` that users have.
    pub users: UserStates,
    parent: Option<NodeId>,
    first_child: Option<NodeId>,
    last_child: Option<NodeId>,
    prev_sibling: Option<NodeId>,
    next_sibling: Option<NodeId>,
}

impl Node {
    #[inline]
    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    #[inline]
    pub fn first_child(&self) -> Option<NodeId> {
        self.first_child
    }

    #[inline]
    pub fn last_child(&self) -> Option<NodeId> {
        self.last_child
    }

    #[inline]
    pub fn prev_sibling(&self) -> Option<NodeId> {
        self.prev_sibling
    }

    #[inline]
    pub fn next_sibling(&self) -> Option<NodeId> {
        self.next_sibling
    }

    #[inline]
    pub fn element(&self) -> Option<&Element> {
        match &self.kind {
            NodeKind::Element(e) => Some(e),
            _ => None,
        }
    }

    #[inline]
    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Text(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
struct Slot {
    generation: NonZeroU32,
    node: Option<Node>,
}

/// A document's nodes.
#[derive(Clone, Debug)]
pub struct Tree {
    slots: Vec<Slot>,
    free: Vec<u32>,
    root: NodeId,
    len: usize,
    /// How many of the live nodes are elements.
    elements: usize,
    /// Elements' generated boxes, `::before` then `::after`: nodes whose parent is the element without being
    /// among its children, so the document's own structure never has them (see [`Tree::rendered`]).
    generated: FastMap<NodeId, [Option<NodeId>; 2]>,
}

/// An element's children with its generated boxes around them: [`Tree::rendered`].
pub type Rendered<'a> =
    std::iter::Chain<std::iter::Chain<std::option::IntoIter<NodeId>, Children<'a>>, std::option::IntoIter<NodeId>>;

impl Default for Tree {
    fn default() -> Self {
        Tree::new()
    }
}

impl Tree {
    /// A tree holding only its [`NodeKind::Document`] root.
    pub fn new() -> Tree {
        Tree::with_capacity(1)
    }

    /// A tree holding only its root, with room for `nodes` nodes (the root among them) before it grows.
    pub fn with_capacity(nodes: usize) -> Tree {
        let mut t = Tree {
            slots: Vec::with_capacity(nodes.max(1)),
            free: Vec::new(),
            root: NodeId {
                index: 0,
                generation: NonZeroU32::MIN,
            },
            len: 0,
            elements: 0,
            generated: FastMap::default(),
        };
        t.root = t.create(NodeKind::Document, Span::default());
        t
    }

    #[inline]
    pub fn root(&self) -> NodeId {
        self.root
    }

    /// Live nodes, the root included.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Gives back the room made for nodes past those it has.
    pub fn shrink_to_fit(&mut self) {
        self.slots.shrink_to_fit();
    }

    /// Live elements: what per-element tables need room for.
    pub fn elements(&self) -> usize {
        self.elements
    }

    /// One past the highest slot index in use: the length per-node side tables need.
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// A detached node; [`Tree::append`] puts it in the tree.
    pub fn create(&mut self, kind: NodeKind, span: Span) -> NodeId {
        self.elements += matches!(kind, NodeKind::Element(_)) as usize;
        let node = Node {
            kind,
            span,
            dirty: Dirty::ALL,
            state: ElementState::default(),
            users: UserStates::default(),
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
        };
        self.len += 1;
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.node = Some(node);
            NodeId {
                index,
                generation: slot.generation,
            }
        } else {
            self.slots.push(Slot {
                generation: NonZeroU32::MIN,
                node: Some(node),
            });
            NodeId {
                index: self.slots.len() as u32 - 1,
                generation: NonZeroU32::MIN,
            }
        }
    }

    #[inline]
    pub fn get(&self, id: NodeId) -> Option<&Node> {
        let slot = self.slots.get(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.node.as_ref()
    }

    #[inline]
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.node.as_mut()
    }

    /// The node; panics if `id` is stale. For ids the caller just got from this tree.
    #[inline]
    pub fn node(&self, id: NodeId) -> &Node {
        self.get(id).expect("stale NodeId")
    }

    #[inline]
    fn node_mut(&mut self, id: NodeId) -> &mut Node {
        self.get_mut(id).expect("stale NodeId")
    }

    #[inline]
    pub fn element(&self, id: NodeId) -> Option<&Element> {
        self.get(id)?.element()
    }

    #[inline]
    pub fn element_mut(&mut self, id: NodeId) -> Option<&mut Element> {
        match &mut self.get_mut(id)?.kind {
            NodeKind::Element(e) => Some(e),
            _ => None,
        }
    }

    /// Makes `child` the last child of `parent`, detaching it from wherever it was.
    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.detach(child);
        let last = self.node(parent).last_child;
        {
            let c = self.node_mut(child);
            c.parent = Some(parent);
            c.prev_sibling = last;
        }
        match last {
            Some(l) => self.node_mut(l).next_sibling = Some(child),
            None => self.node_mut(parent).first_child = Some(child),
        }
        self.node_mut(parent).last_child = Some(child);
        self.mark(parent, Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Puts `child` just before `before`, detaching it from wherever it was.
    pub fn insert_before(&mut self, before: NodeId, child: NodeId) {
        self.detach(child);
        let (parent, prev) = {
            let b = self.node(before);
            (b.parent.expect("insert_before a detached node"), b.prev_sibling)
        };
        {
            let c = self.node_mut(child);
            c.parent = Some(parent);
            c.prev_sibling = prev;
            c.next_sibling = Some(before);
        }
        self.node_mut(before).prev_sibling = Some(child);
        match prev {
            Some(p) => self.node_mut(p).next_sibling = Some(child),
            None => self.node_mut(parent).first_child = Some(child),
        }
        self.mark(parent, Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Takes a node (and its subtree) out of the tree without freeing it.
    pub fn detach(&mut self, id: NodeId) {
        let (parent, prev, next) = {
            let n = self.node(id);
            (n.parent, n.prev_sibling, n.next_sibling)
        };
        let Some(parent) = parent else { return };
        // A generated box leaves its slot, not a list of children.
        if !self.generated.is_empty()
            && let Some(slots) = self.generated.get_mut(&parent)
            && let Some(slot) = slots.iter_mut().find(|s| **s == Some(id))
        {
            *slot = None;
            if *slots == [None, None] {
                self.generated.remove(&parent);
            }
            self.node_mut(id).parent = None;
            self.mark(parent, Dirty::LAYOUT | Dirty::PAINT);
            return;
        }
        match prev {
            Some(p) => self.node_mut(p).next_sibling = next,
            None => self.node_mut(parent).first_child = next,
        }
        match next {
            Some(n) => self.node_mut(n).prev_sibling = prev,
            None => self.node_mut(parent).last_child = prev,
        }
        let n = self.node_mut(id);
        n.parent = None;
        n.prev_sibling = None;
        n.next_sibling = None;
        self.mark(parent, Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Removes a node and its subtree; their ids go stale.
    pub fn remove(&mut self, id: NodeId) {
        assert_ne!(id, self.root, "the root can't be removed");
        self.detach(id);
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            stack.extend(self.children(n));
            if !self.generated.is_empty()
                && let Some(slots) = self.generated.remove(&n)
            {
                stack.extend(slots.into_iter().flatten());
            }
            let slot = &mut self.slots[n.index as usize];
            if let Some(Node {
                kind: NodeKind::Element(_),
                ..
            }) = slot.node.take()
            {
                self.elements -= 1;
            }
            // Past the last generation, the first again (an id that old is long gone).
            slot.generation = slot.generation.checked_add(1).unwrap_or(NonZeroU32::MIN);
            self.free.push(n.index);
            self.len -= 1;
        }
    }

    /// A detached copy of a node and its subtree: kinds and source spans, without interaction state.
    /// [`Tree::append`] puts it in the tree.
    pub fn clone_subtree(&mut self, id: NodeId) -> NodeId {
        let copy = self.create(self.node(id).kind.clone(), self.node(id).span);
        let mut child = self.node(id).first_child;
        while let Some(c) = child {
            let c_copy = self.clone_subtree(c);
            self.append(copy, c_copy);
            child = self.node(c).next_sibling;
        }
        copy
    }

    /// A detached copy, in this tree, of node `id` of tree `from` and its subtree, as [`Tree::clone_subtree`]
    /// copies, but with no source spans: they were in `from`'s source. Both trees' names must be from one
    /// [`crate::Atoms`].
    pub fn graft(&mut self, from: &Tree, id: NodeId) -> NodeId {
        let mut kind = from.node(id).kind.clone();
        if let NodeKind::Element(e) = &mut kind {
            for a in &mut e.attrs {
                a.value_span = Span::default();
            }
        }
        let copy = self.create(kind, Span::default());
        for c in from.children(id) {
            let c_copy = self.graft(from, c);
            self.append(copy, c_copy);
        }
        copy
    }

    /// Element `owner`'s generated boxes: its `::before` and its `::after`.
    #[inline]
    pub fn generated(&self, owner: NodeId) -> [Option<NodeId>; 2] {
        if self.generated.is_empty() {
            return [None, None];
        }
        self.generated.get(&owner).copied().unwrap_or_default()
    }

    /// Makes detached node `node` element `owner`'s `::before` (`which` 0) or `::after` (1): its parent is the
    /// element, but it's in none of its lists of children. The slot must be empty.
    pub fn set_generated(&mut self, owner: NodeId, which: usize, node: NodeId) {
        self.detach(node);
        let slots = self.generated.entry(owner).or_default();
        assert!(slots[which].is_none(), "a generated box's slot is taken");
        slots[which] = Some(node);
        self.node_mut(node).parent = Some(owner);
        self.mark(owner, Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Whether any element has generated boxes.
    pub fn has_generated(&self) -> bool {
        !self.generated.is_empty()
    }

    /// The elements with generated boxes, in no order.
    pub fn generated_owners(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.generated.keys().copied()
    }

    /// Whether `id` is a generated box (see [`Tree::set_generated`]).
    pub fn is_generated(&self, id: NodeId) -> bool {
        !self.generated.is_empty()
            && self
                .get(id)
                .and_then(|n| n.parent)
                .is_some_and(|p| self.generated(p).contains(&Some(id)))
    }

    /// `id`, or the element whose generated box it's in: what stands for it to anything outside layout and paint
    /// (a pointer over a `::before` is over its element).
    pub fn outside_generated(&self, id: NodeId) -> NodeId {
        if self.generated.is_empty() {
            return id;
        }
        std::iter::once(id)
            .chain(self.ancestors(id))
            .find(|&n| self.is_generated(n))
            .and_then(|g| self.node(g).parent)
            .unwrap_or(id)
    }

    /// What's rendered in element `id`, in order: its `::before`, its children and its `::after`.
    #[inline]
    pub fn rendered(&self, id: NodeId) -> Rendered<'_> {
        let [before, after] = self.generated(id);
        before.into_iter().chain(self.children(id)).chain(after)
    }

    /// What's rendered after `id` in its parent (see [`Tree::rendered`]): its next sibling, with the parent's
    /// generated boxes first and last.
    #[inline]
    pub fn next_rendered(&self, id: NodeId) -> Option<NodeId> {
        let n = self.node(id);
        if self.generated.is_empty() {
            return n.next_sibling;
        }
        let Some(p) = n.parent else { return n.next_sibling };
        let [before, after] = self.generated(p);
        if before == Some(id) {
            self.node(p).first_child.or(after)
        } else if after == Some(id) {
            None
        } else {
            n.next_sibling.or(after)
        }
    }

    /// Whether `id` is `ancestor` or under it.
    pub fn is_inside(&self, id: NodeId, ancestor: NodeId) -> bool {
        id == ancestor || self.ancestors(id).any(|a| a == ancestor)
    }

    /// Adds `dirty` to a node's mask.
    pub fn mark(&mut self, id: NodeId, dirty: Dirty) {
        if let Some(n) = self.get_mut(id) {
            n.dirty |= dirty;
        }
    }

    #[inline]
    pub fn children(&self, id: NodeId) -> Children<'_> {
        Children {
            tree: self,
            next: self.get(id).and_then(|n| n.first_child),
        }
    }

    #[inline]
    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.get(id).and_then(|n| n.parent), |&p| self.node(p).parent)
    }

    /// `id` and everything under it, in document order.
    #[inline]
    pub fn descendants(&self, id: NodeId) -> Descendants<'_> {
        Descendants {
            tree: self,
            root: id,
            next: self.get(id).map(|_| id),
        }
    }
}

pub struct Children<'a> {
    tree: &'a Tree,
    next: Option<NodeId>,
}

impl Iterator for Children<'_> {
    type Item = NodeId;
    #[inline]
    fn next(&mut self) -> Option<NodeId> {
        let id = self.next?;
        self.next = self.tree.node(id).next_sibling;
        Some(id)
    }
}

pub struct Descendants<'a> {
    tree: &'a Tree,
    root: NodeId,
    next: Option<NodeId>,
}

impl Iterator for Descendants<'_> {
    type Item = NodeId;
    #[inline]
    fn next(&mut self) -> Option<NodeId> {
        let id = self.next?;
        let n = self.tree.node(id);
        self.next = n.first_child.or_else(|| {
            let mut cur = id;
            loop {
                if cur == self.root {
                    return None;
                }
                let c = self.tree.node(cur);
                if let Some(s) = c.next_sibling {
                    return Some(s);
                }
                cur = c.parent?;
            }
        });
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &mut Tree, s: &str) -> NodeId {
        t.create(NodeKind::Text(s.into()), Span::default())
    }

    #[test]
    fn links_children_in_order() {
        let mut t = Tree::new();
        let r = t.root();
        let a = text(&mut t, "a");
        let b = text(&mut t, "b");
        let c = text(&mut t, "c");
        t.append(r, a);
        t.append(r, c);
        t.insert_before(c, b);
        let names: Vec<_> = t.children(r).map(|n| t.node(n).text().unwrap().to_string()).collect();
        assert_eq!(names, ["a", "b", "c"]);
        t.detach(b);
        assert_eq!(t.children(r).count(), 2);
        assert_eq!(t.node(c).prev_sibling(), Some(a));
    }

    #[test]
    fn clones_a_subtree_detached_and_in_order() {
        let mut t = Tree::new();
        let r = t.root();
        let p = text(&mut t, "p");
        let a = text(&mut t, "a");
        let b = text(&mut t, "b");
        t.append(r, p);
        t.append(p, a);
        t.append(p, b);
        let copy = t.clone_subtree(p);
        assert_eq!(t.node(copy).parent(), None);
        let names: Vec<_> = t
            .descendants(copy)
            .map(|n| t.node(n).text().unwrap().to_string())
            .collect();
        assert_eq!(names, ["p", "a", "b"]);
        assert!(
            t.descendants(copy)
                .all(|n| n == copy || !t.descendants(p).any(|m| m == n))
        );
        assert_eq!(t.children(r).count(), 1);
    }

    #[test]
    fn removed_ids_go_stale_even_when_the_slot_is_reused() {
        let mut t = Tree::new();
        let r = t.root();
        let a = text(&mut t, "a");
        t.append(r, a);
        t.remove(a);
        assert!(t.get(a).is_none());
        let b = text(&mut t, "b");
        assert_eq!(a.index(), b.index());
        assert!(t.get(a).is_none());
        assert_eq!(t.node(b).text(), Some("b"));
        assert_eq!(t.len(), 2);
        assert_ne!(a.to_bits(), b.to_bits(), "the bits tell a reused slot apart");
        assert_eq!(NodeId::from_bits(b.to_bits()), Some(b));
        assert_eq!(NodeId::from_bits(a.to_bits()), Some(a));
        assert!(t.get(NodeId::from_bits(a.to_bits()).unwrap()).is_none());
        assert_ne!(r.to_bits(), 0);
        assert_eq!(NodeId::from_bits(0), None);
        assert_eq!(NodeId::from_bits(12), None, "no generation");
    }

    #[test]
    fn descendants_in_document_order() {
        let mut t = Tree::new();
        let r = t.root();
        let ids: Vec<_> = (0..4).map(|i| text(&mut t, &i.to_string())).collect();
        t.append(r, ids[0]);
        t.append(ids[0], ids[1]);
        t.append(ids[0], ids[2]);
        t.append(r, ids[3]);
        let order: Vec<_> = t.descendants(r).skip(1).collect();
        assert_eq!(order, ids);
        assert_eq!(t.descendants(ids[0]).count(), 3);
        assert_eq!(t.ancestors(ids[2]).collect::<Vec<_>>(), [ids[0], r]);
    }

    #[test]
    fn generated_boxes_are_rendered_but_never_children() {
        let mut t = Tree::new();
        let r = t.root();
        let [owner, child, before, inner, after] = ["o", "c", "b", "i", "a"].map(|s| text(&mut t, s));
        t.append(r, owner);
        t.append(owner, child);
        t.set_generated(owner, 0, before);
        t.append(before, inner);
        t.set_generated(owner, 1, after);
        assert_eq!(t.children(owner).collect::<Vec<_>>(), [child]);
        assert_eq!(t.rendered(owner).collect::<Vec<_>>(), [before, child, after]);
        let walked: Vec<_> = std::iter::successors(Some(before), |&n| t.next_rendered(n)).collect();
        assert_eq!(walked, [before, child, after]);
        assert_eq!(t.descendants(r).skip(1).collect::<Vec<_>>(), [owner, child]);
        assert_eq!(t.descendants(before).collect::<Vec<_>>(), [before, inner]);
        assert!(t.is_generated(before) && !t.is_generated(inner) && !t.is_generated(child));
        assert_eq!(t.outside_generated(inner), owner);
        assert_eq!(t.outside_generated(child), child);
        // Taking one away leaves the children as they were.
        t.remove(after);
        assert_eq!(t.rendered(owner).collect::<Vec<_>>(), [before, child]);
        assert_eq!(t.children(owner).collect::<Vec<_>>(), [child]);
        // Removing the element frees its generated boxes too.
        let live = t.len();
        t.remove(owner);
        assert_eq!(t.len(), live - 4);
        assert!(t.get(inner).is_none() && !t.has_generated());
    }
}
