//! Tree views: a hierarchy's rows in one flat run, with selection and the arrow keys.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use sprig_bind::Var;
use sprig_components::{self as c, TreeMove, TreeRow, tree_key};
use sprig_document::{Document, EventKind, FocusFrom, Key, NodeId};

use crate::basic::set_label;
use crate::{Reply, Ui};

/// A tree view ([`Ui::tree_view`]): what its rows are built into, and the key of the row selected.
pub struct TreeView<K> {
    body: NodeId,
    selected: Var<Option<K>>,
    /// How deep the rows being built are.
    depth: Rc<Cell<u16>>,
    rows: Rc<RefCell<HashMap<NodeId, Entry<K>>>>,
}

impl<K> Clone for TreeView<K> {
    fn clone(&self) -> Self {
        TreeView {
            body: self.body,
            selected: self.selected.clone(),
            depth: self.depth.clone(),
            rows: self.rows.clone(),
        }
    }
}

impl<K> TreeView<K> {
    /// The tree view's element, its rows in it.
    pub fn node(&self) -> NodeId {
        self.body
    }
}

/// A row, as the keys see it.
struct Entry<K> {
    key: K,
    depth: u16,
    /// Whether it's open; `None` for a leaf.
    open: Option<Var<bool>>,
}

impl Ui {
    /// A tree view: its [`Ui::tree_item`]s one under another however deep, the one whose key `selected` holds
    /// shown selected. A click on a row selects it; the arrow keys move through the rows (the selection follows)
    /// and open and close them, and Home and End go to the first and last.
    pub fn tree_view<K: Clone + PartialEq + 'static>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        selected: &Var<Option<K>>,
    ) -> TreeView<K> {
        let body = self.component(doc, parent, &c::TREE_VIEW).node;
        let tree = TreeView {
            body,
            selected: selected.clone(),
            depth: Rc::default(),
            rows: Rc::default(),
        };
        let t = tree.clone();
        self.on(body, move |doc, e| {
            let EventKind::Key { key, .. } = e.kind else {
                return Reply::Unhandled;
            };
            if !matches!(key, Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End) {
                return Reply::Unhandled;
            }
            let rows = t.rows.borrow();
            if !rows.contains_key(&e.node) {
                return Reply::Unhandled;
            }
            // The rows shown, in order: those under a closed row aren't built.
            let order: Vec<NodeId> = doc.tree().children(body).filter(|n| rows.contains_key(n)).collect();
            let shown: Vec<TreeRow> = order
                .iter()
                .map(|n| {
                    let r = &rows[n];
                    TreeRow {
                        depth: r.depth,
                        open: r.open.as_ref().is_some_and(Var::peek),
                        leaf: r.open.is_none(),
                    }
                })
                .collect();
            let Some(at) = order.iter().position(|&n| n == e.node) else {
                return Reply::Unhandled;
            };
            match tree_key(&shown, at, key) {
                TreeMove::Focus(i) => {
                    doc.focus(e.user, Some(order[i]), FocusFrom::Keyboard);
                    t.selected.set(Some(rows[&order[i]].key.clone()));
                }
                TreeMove::Open(i) | TreeMove::Close(i) => {
                    if let Some(o) = &rows[&order[i]].open {
                        o.set(matches!(tree_key(&shown, at, key), TreeMove::Open(_)));
                    }
                }
                TreeMove::Stay => {}
            }
            Reply::Handled
        });
        tree
    }

    /// A row of `tree` keyed by `key`, labeled `label`: give it an icon with [`Ui::icon`] first. With `open`, it
    /// has an arrow that a click opens and closes it with, and `children` builds the rows under it (into the
    /// tree it's given) while it's open; with none, it's a leaf.
    pub fn tree_item<K: Clone + PartialEq + 'static>(
        &mut self,
        doc: &mut Document,
        tree: &TreeView<K>,
        label: &str,
        key: K,
        open: Option<&Var<bool>>,
        mut children: impl FnMut(&mut Ui, &mut Document, &TreeView<K>) + 'static,
    ) -> NodeId {
        let depth = tree.depth.get();
        let made = self.component(doc, tree.body, &c::TREE_ITEM);
        set_label(doc, &made, label);
        self.take_icon(doc, &made);
        let node = made.node;
        doc.set_attr(node, "style", Some(&format!("--d: {depth}")));
        if open.is_none() {
            doc.set_class(node, "leaf", true);
        }
        let (s, k) = (tree.selected.clone(), key.clone());
        self.bind_class(doc, node, "on", move || s.with(|s| s.as_ref() == Some(&k)));
        tree.rows.borrow_mut().insert(
            node,
            Entry {
                key: key.clone(),
                depth,
                open: open.cloned(),
            },
        );
        let rows = tree.rows.clone();
        self.on_drop(move || {
            rows.borrow_mut().remove(&node);
        });
        // A click on the arrow opens or closes it; the row's other clicks select it.
        let toggled = Rc::new(Cell::new(false));
        if let (Some(o), Some(arrow)) = (open, made.handle) {
            let (o, t) = (o.clone(), toggled.clone());
            self.on(arrow, move |_, e| match e.kind {
                EventKind::Press { .. } => {
                    o.update(|open| *open = !*open);
                    t.set(true);
                    Reply::Handled
                }
                _ => Reply::Unhandled,
            });
        }
        let s = tree.selected.clone();
        self.on(node, move |_, e| {
            if e.kind == EventKind::Activated && e.node == node {
                if !toggled.replace(false) {
                    s.set(Some(key.clone()));
                }
                Reply::Handled
            } else {
                Reply::Unhandled
            }
        });
        if let Some(o) = open {
            let c = o.clone();
            self.bind_class(doc, node, "open", move || c.get());
            let (c, t) = (o.clone(), tree.clone());
            self.show_if(
                doc,
                tree.body,
                move || c.get(),
                move |ui, doc, _| {
                    let d = t.depth.replace(depth + 1);
                    children(ui, doc, &t);
                    t.depth.set(d);
                },
            );
        }
        node
    }
}
