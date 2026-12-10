//! Parts of the tree that follow values: shown while a condition holds, or a row per item of a list.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::Hash;
use std::rc::Rc;

use sprig_bind::{Binding, Var};
use sprig_document::{Document, NodeId};

use crate::{Build, BuildRow, Ui};

/// What a part of the tree made, to take away with it.
#[derive(Default)]
pub(crate) struct Scope {
    pub(crate) bindings: Vec<Binding>,
    /// Elements it put handlers on.
    pub(crate) handled: Vec<NodeId>,
    pub(crate) blocks: Vec<u32>,
    /// What it put straight into its block's parent: the elements to remove with it, and to move with its row.
    pub(crate) tops: Vec<NodeId>,
    /// Whether it made ticks or popups, to take away with it.
    pub(crate) extras: bool,
    /// What to run when it goes.
    pub(crate) drops: Vec<Box<dyn FnOnce()>>,
}

/// A part being built: what it makes is its scope's, and what it puts into `parent` goes before `anchor`.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    pub(crate) scope: u32,
    pub(crate) parent: NodeId,
    pub(crate) anchor: Option<NodeId>,
}

/// A part of the tree that follows a value: shown while a condition holds, or a row per item of a list.
pub(crate) struct Block {
    pub(crate) parent: NodeId,
    /// The hidden element its content goes before.
    pub(crate) anchor: NodeId,
    /// The binding that queues it when what it follows changes.
    pub(crate) watch: Binding,
    pub(crate) kind: BlockKind,
}

pub(crate) enum BlockKind {
    If {
        shown: Rc<Cell<bool>>,
        build: Build,
        content: Option<u32>,
    },
    Each(Box<dyn Rows>),
}

/// A keyed list's rows, whatever its items' type.
pub(crate) trait Rows {
    /// Brings the rows in step with the items: rows kept by key, new ones built, gone ones removed, and all in
    /// the items' order before `anchor`.
    fn sync(&mut self, ui: &mut Ui, doc: &mut Document, parent: NodeId, anchor: NodeId);
    /// The rows' scopes, to remove with the list.
    fn scopes(&self) -> Vec<u32>;
}

pub(crate) struct Each<T, K> {
    items: Var<Vec<T>>,
    key: Box<dyn Fn(&T) -> K>,
    row: Rc<RefCell<BuildRow<T>>>,
    rows: Vec<Row<T, K>>,
}

pub(crate) struct Row<T, K> {
    key: K,
    item: Var<T>,
    scope: u32,
}

impl<T: Clone + PartialEq + 'static, K: Eq + Hash + 'static> Rows for Each<T, K> {
    fn sync(&mut self, ui: &mut Ui, doc: &mut Document, parent: NodeId, anchor: NodeId) {
        let items = self.items.peek();
        let mut old: HashMap<K, (Var<T>, u32)> = HashMap::with_capacity(self.rows.len());
        let mut dupes = Vec::new();
        for Row { key, item, scope } in self.rows.drain(..) {
            // Two rows with one key: the first is kept by it, the rest go.
            match old.entry(key) {
                Entry::Occupied(_) => dupes.push(scope),
                Entry::Vacant(v) => {
                    v.insert((item, scope));
                }
            }
        }
        let mut rows = Vec::with_capacity(items.len());
        for item in items {
            let key = (self.key)(&item);
            let row = match old.remove(&key) {
                Some((var, scope)) => {
                    var.set(item);
                    Row { key, item: var, scope }
                }
                None => {
                    let var = ui.binds.var(item);
                    let row = self.row.clone();
                    let v = var.clone();
                    let scope = ui.build_in(doc, parent, Some(anchor), move |ui, doc| {
                        (row.borrow_mut())(ui, doc, parent, v)
                    });
                    Row { key, item: var, scope }
                }
            };
            rows.push(row);
        }
        for s in dupes.into_iter().chain(old.into_values().map(|(_, s)| s)) {
            ui.drop_scope(doc, s);
        }
        // In order: from the last row up, each moved only when what follows it isn't what should.
        let mut next = anchor;
        for r in rows.iter().rev() {
            let Some(scope) = ui.scopes[r.scope as usize].as_ref() else {
                continue;
            };
            for &top in scope.tops.iter().rev() {
                if doc.tree().get(top).and_then(|n| n.next_sibling()) != Some(next) {
                    _ = doc.move_node(top, parent, Some(next));
                }
                next = top;
            }
        }
        self.rows = rows;
    }

    fn scopes(&self) -> Vec<u32> {
        self.rows.iter().map(|r| r.scope).collect()
    }
}

impl Ui {
    // Structure.

    /// Builds `build` into `parent` while `cond` returns true, and takes what it built away while it returns false.
    /// `build` is given the UI, the page and `parent`; it runs again each time `cond` turns true.
    pub fn show_if(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        mut cond: impl FnMut() -> bool + 'static,
        build: impl FnMut(&mut Ui, &mut Document, NodeId) + 'static,
    ) {
        let shown = Rc::new(Cell::new(false));
        let s = shown.clone();
        self.block(
            doc,
            parent,
            BlockKind::If {
                shown,
                build: Box::new(build),
                content: None,
            },
            move |queue| {
                let v = cond();
                if s.get() != v {
                    s.set(v);
                    queue();
                }
            },
        );
    }

    /// Builds a row with `row` for each item of `items` into `parent`, keyed by `key`: when the list changes, a row
    /// whose key is still there is kept (moved to its item's place, its item's value set), and the others are
    /// built or taken away. `row` is given the UI, the page, `parent` and the row's item as a value the row's
    /// widgets follow.
    pub fn each<T, K>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        items: &Var<Vec<T>>,
        key: impl Fn(&T) -> K + 'static,
        row: impl FnMut(&mut Ui, &mut Document, NodeId, Var<T>) + 'static,
    ) where
        T: Clone + PartialEq + 'static,
        K: Eq + Hash + 'static,
    {
        let rows = Each {
            items: items.clone(),
            key: Box::new(key),
            row: Rc::new(RefCell::new(row)),
            rows: Vec::new(),
        };
        let items = items.clone();
        self.block(doc, parent, BlockKind::Each(Box::new(rows)), move |queue| {
            items.with(|_| ());
            queue();
        });
    }

    /// Makes a block in `parent`, watched by `watch` (which calls the function it's given to queue it), and
    /// brings it in step.
    pub(crate) fn block(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        kind: BlockKind,
        mut watch: impl FnMut(&mut dyn FnMut()) + 'static,
    ) {
        let id = match self.free_blocks.pop() {
            Some(id) => id,
            None => {
                self.blocks.push(None);
                (self.blocks.len() - 1) as u32
            }
        };
        let before = self.before(parent);
        let anchor = doc
            .create_element(parent, before, "i", &[("hidden", "")])
            .expect("a widget's parent is an element of the page");
        self.made(parent, anchor);
        let dirty = self.dirty.clone();
        let watch = self
            .binds
            .effect(doc, move |_| watch(&mut || dirty.borrow_mut().push(id)));
        self.blocks[id as usize] = Some(Block {
            parent,
            anchor,
            watch,
            kind,
        });
        self.scope_mut().blocks.push(id);
        if !self.settling {
            self.settle(doc);
        }
    }

    /// Brings the queued blocks in step.
    pub(crate) fn settle(&mut self, doc: &mut Document) {
        self.settling = true;
        loop {
            let Some(id) = self.dirty.borrow_mut().pop() else { break };
            let Some(mut block) = self.blocks.get_mut(id as usize).and_then(Option::take) else {
                continue;
            };
            let (parent, anchor) = (block.parent, block.anchor);
            match &mut block.kind {
                BlockKind::If { shown, build, content } => {
                    if shown.get() && content.is_none() {
                        *content = Some(self.build_in(doc, parent, Some(anchor), |ui, doc| build(ui, doc, parent)));
                    } else if !shown.get()
                        && let Some(s) = content.take()
                    {
                        self.drop_scope(doc, s);
                    }
                }
                BlockKind::Each(rows) => rows.sync(self, doc, parent, anchor),
            }
            self.blocks[id as usize] = Some(block);
        }
        self.settling = false;
    }

    /// Builds `build` in a new scope, putting what goes into `parent` before `anchor`, and returns the scope.
    pub(crate) fn build_in(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        anchor: Option<NodeId>,
        build: impl FnOnce(&mut Ui, &mut Document),
    ) -> u32 {
        let scope = match self.free_scopes.pop() {
            Some(s) => {
                self.scopes[s as usize] = Some(Scope::default());
                s
            }
            None => {
                self.scopes.push(Some(Scope::default()));
                (self.scopes.len() - 1) as u32
            }
        };
        self.building.push(Place { scope, parent, anchor });
        build(self, doc);
        self.building.pop();
        scope
    }

    /// Takes away what scope `s` made: its blocks' content, its bindings and handlers, and its elements.
    pub(crate) fn drop_scope(&mut self, doc: &mut Document, s: u32) {
        let Some(scope) = self.scopes.get_mut(s as usize).and_then(Option::take) else {
            return;
        };
        for b in scope.blocks {
            let Some(block) = self.blocks.get_mut(b as usize).and_then(Option::take) else {
                continue;
            };
            self.binds.remove(block.watch);
            match block.kind {
                BlockKind::If { content, .. } => {
                    if let Some(c) = content {
                        self.drop_scope(doc, c);
                    }
                }
                BlockKind::Each(rows) => {
                    for c in rows.scopes() {
                        self.drop_scope(doc, c);
                    }
                }
            }
            _ = doc.remove(block.anchor);
            self.free_blocks.push(b);
        }
        for b in scope.bindings {
            self.binds.remove(b);
        }
        for n in scope.handled {
            if let Some(hs) = self.handlers.get_mut(&n) {
                hs.retain(|(owner, _)| *owner != s);
                if hs.is_empty() {
                    self.handlers.remove(&n);
                }
            }
        }
        for n in scope.tops {
            _ = doc.remove(n);
        }
        if scope.extras {
            self.ticks.retain(|(owner, _)| *owner != s);
            self.popups.drop_scope(s);
        }
        for done in scope.drops {
            done();
        }
        self.free_scopes.push(s);
    }

    /// How many bindings are kept, handlers' elements are, and scopes are alive: to check that what's taken away
    /// leaves nothing behind.
    pub fn counts(&self) -> (usize, usize, usize) {
        (
            self.binds.len(),
            self.handlers.len(),
            self.scopes.iter().flatten().count(),
        )
    }
}
