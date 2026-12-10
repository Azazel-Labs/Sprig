//! Popups: menus, pickers' lists and context menus, open while a value says so, and closed by a press outside,
//! Escape or a choice, as immediate mode's are.

use sprig_bind::Var;
use sprig_document::{Document, ElementState, Event, EventKind, FocusFrom, Key, NodeId};

use crate::{Shared, Ui};

/// What the pointer resting on a popup's header does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hover {
    /// Nothing.
    Off,
    /// Opens it while another popup of its group is open: a menu bar's menus.
    Switch,
    /// Opens it, and the pointer on another of its group's items closes it: a submenu.
    Open,
}

/// A popup the UI closes for the page: what opens it is its widget's.
pub(crate) struct Popup {
    pub(crate) scope: u32,
    /// What a press inside keeps it open: the header and the popup.
    pub(crate) area: NodeId,
    pub(crate) open: Var<bool>,
    /// Opening it closes the others of its group: the element its area is in.
    pub(crate) group: Option<NodeId>,
    /// The header it opens from, for [`Hover`].
    pub(crate) head: Option<NodeId>,
    pub(crate) hover: Hover,
    /// Where the focus goes back to when a choice closes it.
    pub(crate) back: Option<NodeId>,
    /// Places it while it's open, each update (it keeps in view as it's drawn).
    pub(crate) place: Box<dyn FnMut(&mut Document)>,
    /// Whether it was open after the last update.
    pub(crate) was: bool,
}

#[derive(Default)]
pub(crate) struct Popups {
    pub(crate) list: Vec<Popup>,
}

impl Popups {
    /// Closes the open popups that a press went down outside of, and all of them on Escape: before the handlers
    /// see the events, so a press on a header opens its popup after the others closed.
    pub(crate) fn before(&mut self, doc: &Document, events: &[Event]) {
        if !self.list.iter().any(|p| p.open.peek()) {
            return;
        }
        for e in events {
            match e.kind {
                EventKind::Press { .. } | EventKind::ContextMenu { .. } => {
                    for p in &self.list {
                        if p.open.peek() && !contains(doc, p.area, e.node) {
                            p.open.set(false);
                        }
                    }
                }
                EventKind::Key { key: Key::Escape, .. } => {
                    for p in &self.list {
                        if p.open.peek() {
                            p.open.set(false);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// After the handlers: closes every popup when a choice was made, opens a menu the pointer rests on, keeps
    /// one popup of a group open, closes what's in a closed popup, and places the open ones.
    pub(crate) fn after(&mut self, doc: &mut Document, shared: &Shared) {
        if let Some(user) = shared.closing.take() {
            // The focus goes back to where the outermost open popup came from.
            let back = self
                .list
                .iter()
                .filter(|p| p.open.peek())
                .filter(|p| {
                    !self
                        .list
                        .iter()
                        .any(|q| q.area != p.area && contains(doc, q.area, p.area))
                })
                .find_map(|p| p.back);
            for p in &self.list {
                if p.open.peek() {
                    p.open.set(false);
                }
            }
            if let Some(b) = back {
                shared.focus_next(user, b, FocusFrom::Keyboard, false);
            }
        }
        let hovered =
            |doc: &Document, n: NodeId| doc.tree().get(n).is_some_and(|n| n.state.contains(ElementState::HOVER));
        for i in 0..self.list.len() {
            let p = &self.list[i];
            let Some(head) = p.head else { continue };
            let open = p.open.peek();
            match p.hover {
                Hover::Off => {}
                Hover::Switch => {
                    if !open
                        && hovered(doc, head)
                        && self
                            .list
                            .iter()
                            .any(|q| q.group == p.group && q.area != p.area && q.open.peek())
                    {
                        p.open.set(true);
                    }
                }
                Hover::Open => {
                    if !open && hovered(doc, head) {
                        p.open.set(true);
                    } else if open && let Some(g) = p.group {
                        // The pointer on another item of the menu it's in closes it.
                        let other = doc.tree().children(g).any(|c| c != p.area && hovered(doc, c));
                        if other {
                            p.open.set(false);
                        }
                    }
                }
            }
        }
        // One open popup a group: the one that opened last.
        for i in 0..self.list.len() {
            let p = &self.list[i];
            if p.open.peek() && !p.was && p.group.is_some() {
                for (j, q) in self.list.iter().enumerate() {
                    if j != i && q.group == p.group && q.open.peek() {
                        q.open.set(false);
                    }
                }
            }
        }
        // What's in a closed popup closes with it.
        for i in 0..self.list.len() {
            let p = &self.list[i];
            if p.open.peek()
                && self
                    .list
                    .iter()
                    .any(|q| q.area != p.area && !q.open.peek() && contains(doc, q.area, p.area))
            {
                p.open.set(false);
            }
        }
        for p in &mut self.list {
            p.was = p.open.peek();
            if p.was {
                (p.place)(doc);
            }
        }
    }

    pub(crate) fn drop_scope(&mut self, s: u32) {
        self.list.retain(|p| p.scope != s);
    }
}

impl Ui {
    /// Has the UI close `popup` for the page, while the part of the tree being built lasts.
    pub(crate) fn popup(&mut self, mut popup: Popup) {
        popup.scope = self.place().scope;
        popup.was = popup.open.peek();
        self.popups.list.push(popup);
        self.scope_mut().extras = true;
    }
}

/// Whether `node` is `ancestor` or inside it.
pub(crate) fn contains(doc: &Document, ancestor: NodeId, node: NodeId) -> bool {
    let tree = doc.tree();
    let mut at = Some(node);
    while let Some(n) = at {
        if n == ancestor {
            return true;
        }
        at = tree.get(n).and_then(|n| n.parent());
    }
    false
}
