//! Carrying what users did on a page into a new version of it: what live reload keeps.

use std::collections::HashMap;
use std::fmt::Write as _;

use sprig_dom::{Atom, ElementState, NodeId, NodeKind, USERS};

use crate::Document;
use crate::focus::{FocusFrom, User};

impl Document {
    /// Carries what users did on `old`, an earlier version of this page, into this one, for a live reload that
    /// loses nothing: how far each scroll container is scrolled, each user's focus and their caret and selection
    /// in the field they're editing, what's been typed into text fields and text areas, checkboxes and radio
    /// buttons checked, sliders' values and selects' choices, and compatible host effect inputs (register the
    /// effects first). Call it before this document's first update.
    ///
    /// Elements are matched by `id`, or else by their place under the nearest element with one (the second `li`
    /// of the first `ul`). What markup sets that the new version changed is the new version's: a field whose
    /// `value` attribute (or a text area whose text) was edited starts from it, as does a checkbox whose `checked`
    /// was, or a select whose options were.
    pub fn keep_state_from(&mut self, old: &Document) {
        let mut places = HashMap::new();
        let mut prefix = String::new();
        index_places(self, self.tree.root(), &mut prefix, &mut places);
        let find = |node: NodeId| {
            let mut key = String::new();
            place(old, node, &mut key);
            places.get(&key).copied()
        };

        // Values and checks, unless the markup that sets them changed.
        for n in old.tree.descendants(old.tree.root()) {
            let Some(e) = old.tree.element(n) else { continue };
            let tag = old.atoms.name(e.tag);
            if !matches!(tag, "input" | "textarea" | "select") {
                continue;
            }
            let Some(to) = find(n) else { continue };
            if self.tree.element(to).map(|e| self.atoms.name(e.tag)) != Some(tag) {
                continue;
            }
            if let Some(on) = old.checked(n) {
                if old.has_attr(n, "checked") == self.has_attr(to, "checked") {
                    self.set_checked(to, on);
                }
            } else if old.markup_value(n) == self.markup_value(to) {
                // A `multiple` select keeps all it chose; anything else, its value.
                if let Some(values) = old.picked_values(n) {
                    self.set_picked_values(to, &values);
                } else if let Some(v) = old.value(n) {
                    self.set_value(to, v);
                }
            }
        }

        // The focus domain, then focus, and the selection in a field.
        self.join_domain_of(old);
        for number in 1..=USERS {
            let user = User::new(number).expect("a user");
            let Some(f) = old.focused(user) else { continue };
            let Some(to) = find(f).filter(|&n| self.takes_focus(n)) else {
                continue;
            };
            let bit = 1 << (number - 1);
            let shown = old
                .tree
                .get(f)
                .is_some_and(|n| n.users.get(ElementState::FOCUS_VISIBLE) & bit != 0);
            self.move_focus(
                user,
                Some(to),
                if shown { FocusFrom::Keyboard } else { FocusFrom::Pointer },
            );
            self.set_pointer_focus(user, old.pointer_focus(user));
            if let Some(s) = old.selection(user)
                && self.editing(user) == Some(to)
            {
                self.select(user, s.anchor, s.caret);
            }
        }
        self.let_go_of_domain(old);

        // Host values follow matching elements where the new document has a compatible registration.
        for (&n, entries) in &old.media.effect_inputs {
            if let Some(to) = find(n) {
                for input in entries {
                    let _ = self.set_effect_input(to, &input.effect, &input.param, Some(input.value));
                }
            }
        }
        // Scroll offsets: fitted to the new version's ranges at its first update.
        for (&n, &offset) in &old.media.scroll {
            if let Some(to) = find(n) {
                self.media.scroll.insert(to, offset);
            }
        }
    }

    fn has_attr(&self, node: NodeId, name: &str) -> bool {
        self.tree
            .element(node)
            .is_some_and(|e| e.attrs.iter().any(|a| self.atoms.name(a.name) == name))
    }

    /// What markup says a field's, slider's or select's value starts as: its `value` attribute; a text area's
    /// text; a select's options, their values and which are `selected`.
    fn markup_value(&self, node: NodeId) -> String {
        let tree = &self.tree;
        let attr = |n: NodeId, name: &str| {
            tree.element(n)
                .and_then(|e| e.attrs.iter().find(|a| self.atoms.name(a.name) == name))
                .map(|a| a.value.as_str())
        };
        let tag = |n: NodeId| tree.element(n).map(|e| self.atoms.name(e.tag));
        let mut out = String::new();
        match tag(node) {
            Some("textarea") => {
                for c in tree.children(node).filter(|&c| tag(c) == Some("sprig-default")) {
                    for t in tree.descendants(c) {
                        if let NodeKind::Text(s) = &tree.node(t).kind {
                            out.push_str(s);
                        }
                    }
                }
            }
            Some("select") => {
                for o in tree.descendants(node).filter(|&o| tag(o) == Some("option")) {
                    let selected = if attr(o, "selected").is_some() { "*" } else { "" };
                    _ = writeln!(out, "{}{selected}", attr(o, "value").unwrap_or(""));
                }
            }
            _ => out.push_str(attr(node, "value").unwrap_or("")),
        }
        out
    }
}

/// Where element `node` is: under the nearest element with an `id` (itself, if it has one) or the document, the
/// tag of each element on the way down and how many before it under its parent have that tag.
fn place(doc: &Document, node: NodeId, out: &mut String) {
    let tree = &doc.tree;
    let mut steps = Vec::new();
    let mut n = node;
    while let Some(e) = tree.element(n) {
        if let Some(id) = e.id {
            steps.push((Some(id), e.tag, 0));
            break;
        }
        let parent = tree.node(n).parent();
        let index = parent.map_or(0, |p| {
            tree.children(p)
                .take_while(|&c| c != n)
                .filter(|&c| tree.element(c).is_some_and(|c| c.tag == e.tag))
                .count()
        });
        steps.push((None, e.tag, index));
        match parent {
            Some(p) => n = p,
            None => break,
        }
    }
    for &(id, tag, index) in steps.iter().rev() {
        push_step(doc, id, tag, index, out);
    }
}

fn push_step(doc: &Document, id: Option<Atom>, tag: Atom, index: usize, out: &mut String) {
    match id {
        Some(id) => {
            out.clear();
            _ = write!(out, "/#{}", doc.atoms.name(id));
        }
        None => _ = write!(out, "/{}:{index}", doc.atoms.name(tag)),
    }
}

/// [`place`] for every element under `node`, found in one walk down.
fn index_places(doc: &Document, node: NodeId, prefix: &mut String, out: &mut HashMap<String, NodeId>) {
    let tree = &doc.tree;
    let mut counts: Vec<(Atom, usize)> = Vec::new();
    for c in tree.children(node) {
        let Some(e) = tree.element(c) else { continue };
        let index = match counts.iter_mut().find(|(t, _)| *t == e.tag) {
            Some((_, n)) => {
                *n += 1;
                *n - 1
            }
            None => {
                counts.push((e.tag, 1));
                0
            }
        };
        let len = prefix.len();
        let saved = e.id.map(|_| prefix.clone());
        push_step(doc, e.id, e.tag, index, prefix);
        out.insert(prefix.clone(), c);
        index_places(doc, c, prefix, out);
        match saved {
            Some(s) => *prefix = s,
            None => prefix.truncate(len),
        }
    }
}

#[cfg(test)]
mod tests;
