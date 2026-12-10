//! List boxes: a select that's `multiple`, or has a `size` over 1, shows its options all the time, `size` rows
//! of them (4 by default), in a `sprig-list` box that scrolls. Its options' `sprig-option`s are made with it and
//! made again when its options change. The chosen ones match `:checked`; the one the keys are on has class
//! `active`, and it's scrolled into view when they move.
//!
//! A click chooses an option, and only it. In a `multiple` one, a Ctrl (or Command) click adds it or lets it go,
//! and a Shift click chooses the options from the last clicked to it. The arrow keys, Home and End move the keys
//! and choose the option they come to; with Shift, the options from the last chosen alone to it; with Ctrl, they
//! only move the keys. Space chooses the option the keys are on, or in a `multiple` one adds it or lets it go,
//! and Ctrl+A chooses them all. Each choice is a [`KeyOutcome::Edited`] of the select.

use sprig_dom::NodeId;

use super::Key;
use crate::Document;
use crate::focus::{KeyOutcome, User};

/// A `sprig-list`'s style: as tall as `rows` options, each a line and its padding.
pub(super) fn height(rows: u32) -> String {
    let rows = rows as f32;
    format!(
        "height: calc({}em + {}px)",
        crate::tree::num(rows * 1.2),
        crate::tree::num(rows * 2.0)
    )
}

/// What a choice did: an edit of select `node`, or only a press.
fn outcome(changed: bool, node: NodeId) -> KeyOutcome {
    if changed {
        KeyOutcome::Edited(node)
    } else {
        KeyOutcome::Pressed
    }
}

impl Document {
    /// Whether select `node` is a list box, whether it's `multiple`, and how many rows a list box shows.
    pub(super) fn list_shape(&self, node: NodeId) -> (bool, bool, u32) {
        let multiple = self.attr(node, "multiple").is_some();
        let size = self
            .attr(node, "size")
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0);
        (
            multiple || size > 1,
            multiple,
            if size > 0 { size.min(1000) } else { 4 },
        )
    }

    /// Makes select `i` a drop-down or a list box again, after its `multiple` or `size` changed, keeping what's
    /// chosen (the first, when it can only have one).
    pub(super) fn reshape_select(&mut self, i: usize) {
        let s = &self.selects.list[i];
        let node = s.node;
        let (list, multiple, _) = self.list_shape(node);
        if (list, multiple) == (s.list, s.multiple) {
            if list {
                self.refill_list(i);
            }
            return;
        }
        let mut picked = s.picked.clone();
        if !multiple {
            picked.truncate(1);
        }
        self.close_select(i);
        // Out of the list first: taking its boxes away would let go of it anyway.
        self.selects.list.remove(i);
        let parts: Vec<NodeId> = self
            .tree
            .children(node)
            .filter(|&c| self.tag_name(c).is_some_and(|t| super::PARTS.contains(&t)))
            .collect();
        for c in parts {
            let _ = self.remove(c);
        }
        self.make_select(node, Some(picked));
        let parts: Vec<NodeId> = self
            .tree
            .children(node)
            .filter(|&c| self.tag_name(c).is_some_and(|t| super::PARTS.contains(&t)))
            .collect();
        for c in parts {
            self.added(node, c, false);
        }
    }

    /// Makes list box `i`'s `sprig-list` again, from its options as they are now: the keys and the scroll offset
    /// stay where they were.
    pub(super) fn refill_list(&mut self, i: usize) {
        let s = &self.selects.list[i];
        let (node, old) = (s.node, s.shown);
        let options = self.options_of(node);
        let active = s.active.filter(|a| options.contains(a));
        let anchor = s.anchor.filter(|a| options.contains(a));
        let list = self.build_element("sprig-list", &[("style", &height(self.list_shape(node).2))]);
        let mirrors = self.fill_options(list, node, active);
        if let Some(&offset) = self.media.scroll.get(&old) {
            self.media.scroll.insert(list, offset);
        }
        // In before the old one goes, which lets go of a select whose box is gone.
        self.tree.append(node, list);
        self.added(node, list, false);
        let s = &mut self.selects.list[i];
        (s.shown, s.mirrors, s.active, s.anchor) = (list, mirrors, active, anchor);
        let _ = self.remove(old);
    }

    /// Chooses the options of select `i` from `from` to `to` (in either order), and only them, skipping disabled
    /// ones. Returns whether the choice changed.
    fn pick_range(&mut self, i: usize, from: NodeId, to: NodeId) -> bool {
        let options = self.options_of(self.selects.list[i].node);
        let (Some(a), Some(b)) = (
            options.iter().position(|&o| o == from),
            options.iter().position(|&o| o == to),
        ) else {
            return false;
        };
        let picked: Vec<NodeId> = options[a.min(b)..=a.max(b)]
            .iter()
            .copied()
            .filter(|&o| !self.option_disabled(o))
            .collect();
        if picked == self.selects.list[i].picked {
            return false;
        }
        self.show_picked(i, picked);
        true
    }

    /// What `user`'s click on list box `i`'s option `option` (not disabled) does.
    pub(super) fn list_click(&mut self, user: User, i: usize, option: NodeId) -> KeyOutcome {
        let s = &self.selects.list[i];
        let node = s.node;
        if self.attr(node, "disabled").is_some() {
            return KeyOutcome::Ignored;
        }
        let mods = self.modifiers(user);
        let changed = if s.multiple && (mods.ctrl || mods.meta) {
            let on = !s.picked.contains(&option);
            self.selects.list[i].anchor = Some(option);
            self.pick(i, option, on)
        } else if s.multiple && mods.shift {
            let from = s.anchor.unwrap_or(option);
            self.pick_range(i, from, option)
        } else {
            self.selects.list[i].anchor = Some(option);
            self.choose(i, option)
        };
        self.set_active(i, Some(option));
        outcome(changed, node)
    }

    /// What a key of `user`'s (with Shift, `shift`) does to list box `i`, which has their focus. `None` when the
    /// key isn't the list box's.
    pub(super) fn list_key(&mut self, user: User, i: usize, key: Key, shift: bool) -> Option<KeyOutcome> {
        let s = &self.selects.list[i];
        let (node, multiple) = (s.node, s.multiple);
        let options: Vec<NodeId> = self
            .options_of(node)
            .into_iter()
            .filter(|&o| !self.option_disabled(o))
            .collect();
        let active = s.active.or(s.chosen()).filter(|a| options.contains(a));
        let at = active.and_then(|f| options.iter().position(|&o| o == f));
        let last = options.len().checked_sub(1);
        let to = match key {
            Key::Up | Key::Left => at.map_or(last, |a| Some(a.saturating_sub(1))),
            Key::Down | Key::Right => at.map_or(Some(0), |a| Some((a + 1).min(last.unwrap_or(0)))),
            Key::Home => Some(0),
            Key::End => last,
            Key::Space => {
                let Some(a) = active else {
                    return Some(KeyOutcome::Pressed);
                };
                self.selects.list[i].anchor = Some(a);
                let changed = if multiple {
                    let on = !self.selects.list[i].picked.contains(&a);
                    self.pick(i, a, on)
                } else {
                    self.choose(i, a)
                };
                self.set_active(i, Some(a));
                return Some(outcome(changed, node));
            }
            Key::SelectAll if multiple => {
                let changed = options != self.selects.list[i].picked;
                if changed {
                    self.show_picked(i, options);
                }
                return Some(outcome(changed, node));
            }
            _ => return None,
        };
        let Some(&to) = to.and_then(|t| options.get(t)) else {
            return Some(KeyOutcome::Pressed);
        };
        let mods = self.modifiers(user);
        let changed = if multiple && shift {
            let from = self.selects.list[i].anchor.unwrap_or(to);
            self.pick_range(i, from, to)
        } else if multiple && (mods.ctrl || mods.meta) {
            false
        } else {
            self.selects.list[i].anchor = Some(to);
            self.choose(i, to)
        };
        self.set_active(i, Some(to));
        Some(outcome(changed, node))
    }

    /// The values of the options a `multiple` select `node` has chosen; `None` for any other node.
    pub(crate) fn picked_values(&self, node: NodeId) -> Option<Vec<String>> {
        let s = self.selects.list.iter().find(|s| s.node == node && s.multiple)?;
        Some(s.picked.iter().map(|&o| self.option_value(o)).collect())
    }

    /// Chooses the options of a `multiple` select `node` whose values are among `values`, and only them.
    pub(crate) fn set_picked_values(&mut self, node: NodeId, values: &[String]) {
        let Some(i) = self.select_index(node).filter(|&i| self.selects.list[i].multiple) else {
            return;
        };
        let picked: Vec<NodeId> = self
            .options_of(node)
            .into_iter()
            .filter(|&o| values.contains(&self.option_value(o)))
            .collect();
        if picked != self.selects.list[i].picked {
            self.show_picked(i, picked);
        }
    }
}

#[cfg(test)]
mod tests;
