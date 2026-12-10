//! Drop-down lists: `<select>` with `<option>`s, which `<optgroup>`s may group.
//!
//! A select shows its chosen option's label in an anonymous `sprig-shown` box, with a `sprig-arrow` after it;
//! its options aren't rendered. Opened (`:open`) by a click, Space or Enter, it holds a `sprig-picker` box, fixed
//! under it (or over it, when there's no room below), with a `sprig-option` for each option and a `sprig-group`
//! for each group's label: made when it opens, dropped when it closes. The chosen option and its `sprig-option`
//! match `:checked`; the `sprig-option` the keys are on has class `active`.
//!
//! Closed, the arrow keys choose the option before or after, and Home and End the first and last. Open, they
//! move `active`, and Enter or Space chooses it, as a click on a `sprig-option` does. Escape, Tab or a press
//! anywhere else closes it. Disabled options are skipped. Each choice is a [`KeyOutcome::Edited`] of the select.
//!
//! Options added, removed or relabeled are taken in by the next update: the chosen one stays chosen while it's
//! there, and otherwise the last with `selected` is, or the first that isn't disabled. A copy of a select starts
//! from that too, as HTML's does.
//!
//! A select that's `multiple`, or has a `size` over 1, is a list box instead (see [`list`]): its options always
//! shown, `size` rows of them (4 by default), in a `sprig-list` box that scrolls.

mod list;

use sprig_dom::{ElementState, NodeId, NodeKind, Span};

use crate::Document;
use crate::focus::{Key, KeyOutcome, User};

/// The anonymous boxes a select holds.
const PARTS: &[&str] = &["sprig-shown", "sprig-arrow", "sprig-picker", "sprig-list"];

/// A select and its anonymous boxes.
#[derive(Debug)]
struct Select {
    node: NodeId,
    /// Its anonymous box: a drop-down's `sprig-shown`, or a list box's `sprig-list`.
    shown: NodeId,
    /// The text node in a drop-down's `sprig-shown`; a list box has none.
    text: Option<NodeId>,
    /// Whether it's a list box, and whether it's `multiple`, which can choose any number of options.
    list: bool,
    multiple: bool,
    /// The chosen options, in their order: one at most, unless it's `multiple`.
    picked: Vec<NodeId>,
    /// Its value: the first chosen option's `value`, or else its text.
    value: String,
    /// While it's open: its `sprig-picker`. A list box has none, but always has the rest: each option's
    /// `sprig-option`, and the option the keys are on.
    picker: Option<NodeId>,
    mirrors: Vec<(NodeId, NodeId)>,
    active: Option<NodeId>,
    /// Where a list box's Shift click or Shift arrow picks from.
    anchor: Option<NodeId>,
}

impl Select {
    /// The first chosen option.
    fn chosen(&self) -> Option<NodeId> {
        self.picked.first().copied()
    }
}

/// The document's selects.
#[derive(Debug, Default)]
pub(crate) struct Selects {
    list: Vec<Select>,
    /// Whether options were added, removed or changed since the last update.
    stale: bool,
}

impl Selects {
    /// Whether a select is open, whose picker the update places.
    pub(crate) fn any_open(&self) -> bool {
        self.list.iter().any(|s| s.picker.is_some())
    }
}

impl Document {
    /// Gives each `select` element in `root`'s subtree its anonymous boxes, when the page is read or nodes are
    /// added (a copy of one is given them afresh). The caller records what's added.
    pub(crate) fn find_selects(&mut self, root: NodeId) {
        let Some(tag) = self.atoms.get("select") else { return };
        let selects: Vec<NodeId> = self
            .tree
            .descendants(root)
            .filter(|&n| self.tree.element(n).is_some_and(|e| e.tag == tag))
            .collect();
        for node in selects {
            self.make_select(node, None);
        }
    }

    /// Gives select `node` its anonymous boxes (the caller records them as added), with `picked` chosen: by
    /// default, the options with `selected`.
    fn make_select(&mut self, node: NodeId, picked: Option<Vec<NodeId>>) {
        let parts: Vec<NodeId> = self
            .tree
            .children(node)
            .filter(|&c| self.tag_name(c).is_some_and(|t| PARTS.contains(&t)))
            .collect();
        for c in parts {
            self.tree.remove(c);
        }
        if let Some(n) = self.tree.get_mut(node) {
            n.state.set(ElementState::OPEN, false);
        }
        let (list, multiple, rows) = self.list_shape(node);
        let (shown, text) = if list {
            (
                self.new_element(node, "sprig-list", &[("style", &list::height(rows))]),
                None,
            )
        } else {
            let shown = self.new_element(node, "sprig-shown", &[]);
            let text = self.tree.create(NodeKind::Text("".into()), Span::default());
            self.tree.append(shown, text);
            self.new_element(node, "sprig-arrow", &[]);
            (shown, Some(text))
        };
        let picked = picked.unwrap_or_else(|| {
            self.options_of(node)
                .into_iter()
                .filter(|&o| self.attr(o, "selected").is_some())
                .collect()
        });
        self.selects.list.push(Select {
            node,
            shown,
            text,
            list,
            multiple,
            picked,
            value: String::new(),
            picker: None,
            mirrors: Vec::new(),
            active: None,
            anchor: None,
        });
        let i = self.selects.list.len() - 1;
        self.sync_select(i);
        if list {
            let active = self.selects.list[i].chosen();
            let mirrors = self.fill_options(shown, node, active);
            let s = &mut self.selects.list[i];
            (s.mirrors, s.active) = (mirrors, active);
        }
    }

    /// An element's tag name.
    pub(crate) fn tag_name(&self, node: NodeId) -> Option<&str> {
        self.tree.element(node).map(|e| self.atoms.name(e.tag))
    }

    /// Lets go of the selects whose nodes were removed from the tree.
    pub(crate) fn forget_selects(&mut self) {
        let tree = &self.tree;
        self.selects.list.retain(|s| {
            tree.get(s.node).is_some() && tree.get(s.shown).is_some() && s.text.is_none_or(|t| tree.get(t).is_some())
        });
        for s in &mut self.selects.list {
            if s.picker.is_some_and(|p| tree.get(p).is_none()) {
                s.picker = None;
                s.mirrors.clear();
                s.active = None;
            }
        }
    }

    fn select_index(&self, node: NodeId) -> Option<usize> {
        self.selects.list.iter().position(|s| s.node == node)
    }

    /// Takes in a change at `node` (added, about to be removed, or its text or attributes changed): when it's an
    /// option of a select, or in one, the next update looks at the select's options again.
    pub(crate) fn select_content_changed(&mut self, node: NodeId) {
        if self.selects.list.is_empty() || self.selects.stale {
            return;
        }
        // What's made here (a picker, a shown label) isn't a change to the options.
        for n in std::iter::once(node).chain(self.tree.ancestors(node)) {
            if self.tag_name(n).is_some_and(|t| PARTS.contains(&t)) {
                return;
            }
            if self.select_index(n).is_some() {
                self.selects.stale = true;
                return;
            }
        }
    }

    /// Takes in an attribute change on `node`: `selected` set on an option chooses it, and `multiple` or `size`
    /// changed on a select may turn it from a drop-down to a list box or back.
    pub(crate) fn select_attr_changed(&mut self, node: NodeId, name: &str) {
        if self.selects.list.is_empty() {
            return;
        }
        if let Some(i) = self.select_index(node) {
            match name {
                "disabled" if self.attr(node, "disabled").is_some() => self.close_select(i),
                "multiple" | "size" => self.reshape_select(i),
                _ => {}
            }
            return;
        }
        if name == "selected"
            && self.attr(node, "selected").is_some()
            && let Some(i) = self.select_of_option(node)
        {
            self.pick(i, node, true);
        }
        self.select_content_changed(node);
    }

    /// The select option `node` is in, directly or through an `optgroup`.
    fn select_of_option(&self, node: NodeId) -> Option<usize> {
        let parent = self.tree.node(node).parent()?;
        match self.select_index(parent) {
            Some(i) => Some(i),
            None if self.tag_name(parent) == Some("optgroup") => self.select_index(self.tree.node(parent).parent()?),
            None => None,
        }
    }

    /// Looks at the options of the selects whose options changed: keeps the chosen one if it's still there,
    /// relabels it, and remakes an open picker.
    pub(crate) fn sync_selects(&mut self) {
        if !std::mem::take(&mut self.selects.stale) {
            return;
        }
        for i in 0..self.selects.list.len() {
            self.sync_select(i);
            // An open one's picker is made again, the keys staying where they were; a list box's list too.
            if self.selects.list[i].list {
                self.refill_list(i);
            } else if self.selects.list[i].picker.is_some() {
                let active = self.selects.list[i].active;
                self.close_select(i);
                self.open_select(i, active);
            }
        }
    }

    /// Chooses select `i`'s options again from what's there: those chosen that still are, and when a drop-down's
    /// is gone, the last with `selected`, or else the first that isn't disabled.
    fn sync_select(&mut self, i: usize) {
        let s = &self.selects.list[i];
        let options = self.options_of(s.node);
        let mut picked: Vec<NodeId> = options.iter().copied().filter(|o| s.picked.contains(o)).collect();
        if !s.multiple {
            let chosen = picked
                .last()
                .copied()
                .or_else(|| {
                    options
                        .iter()
                        .rev()
                        .copied()
                        .find(|&o| self.attr(o, "selected").is_some())
                })
                .or_else(|| options.iter().copied().find(|&o| !self.option_disabled(o)));
            picked = chosen.into_iter().collect();
        }
        for &o in &options {
            self.set_state(o, ElementState::CHECKED, picked.contains(&o));
        }
        self.selects.list[i].picked.clear();
        self.show_picked(i, picked);
    }

    /// Makes `picked` (in their order) select `i`'s chosen options and shows them: the first's label, its value,
    /// `:checked`.
    fn show_picked(&mut self, i: usize, picked: Vec<NodeId>) {
        let s = &mut self.selects.list[i];
        let was = std::mem::take(&mut s.picked);
        let text = s.text;
        for w in was.into_iter().filter(|w| !picked.contains(w)) {
            self.set_state(w, ElementState::CHECKED, false);
        }
        for &o in &picked {
            self.set_state(o, ElementState::CHECKED, true);
        }
        let (label, value) = match picked.first() {
            Some(&o) => (self.option_label(o), self.option_value(o)),
            None => (String::new(), String::new()),
        };
        if let Some(text) = text {
            self.set_text(text, &label);
        }
        let mirrors: Vec<(NodeId, NodeId)> = self.selects.list[i].mirrors.clone();
        for (o, m) in mirrors {
            self.set_state(m, ElementState::CHECKED, picked.contains(&o));
        }
        let s = &mut self.selects.list[i];
        s.picked = picked;
        s.value = value;
    }

    /// Chooses option `option` of select `i`, and only it. Returns whether the choice changed.
    fn choose(&mut self, i: usize, option: NodeId) -> bool {
        if self.selects.list[i].picked == [option] {
            return false;
        }
        self.show_picked(i, vec![option]);
        true
    }

    /// Chooses option `option` of select `i` (`on`) or lets it go: one of a `multiple` select's on its own; in
    /// another, choosing one lets the last go, and letting the chosen one go does nothing. Returns whether the
    /// choice changed.
    fn pick(&mut self, i: usize, option: NodeId, on: bool) -> bool {
        let s = &self.selects.list[i];
        if s.picked.contains(&option) == on {
            return false;
        }
        if !s.multiple {
            return on && self.choose(i, option);
        }
        let picked = self
            .options_of(s.node)
            .into_iter()
            .filter(|&o| if o == option { on } else { s.picked.contains(&o) })
            .collect();
        self.show_picked(i, picked);
        true
    }

    /// A select's options, in order: its own and its groups'.
    fn options_of(&self, node: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        for c in self.tree.children(node) {
            match self.tag_name(c) {
                Some("option") => out.push(c),
                Some("optgroup") => out.extend(self.tree.children(c).filter(|&o| self.tag_name(o) == Some("option"))),
                _ => {}
            }
        }
        out
    }

    /// Whether an option is disabled, or in a disabled group.
    fn option_disabled(&self, option: NodeId) -> bool {
        self.attr(option, "disabled").is_some()
            || self
                .tree
                .node(option)
                .parent()
                .is_some_and(|p| self.tag_name(p) == Some("optgroup") && self.attr(p, "disabled").is_some())
    }

    /// An option's (or a group's) text, its spaces collapsed as HTML collapses them.
    fn text_of(&self, node: NodeId) -> String {
        let mut out = String::new();
        for n in self.tree.descendants(node) {
            if let Some(t) = self.tree.node(n).text() {
                for word in t.split_ascii_whitespace() {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(word);
                }
            }
        }
        out
    }

    /// What an option shows: its `label`, or its text.
    fn option_label(&self, option: NodeId) -> String {
        match self.attr(option, "label") {
            Some(l) if !l.is_empty() => l.to_owned(),
            _ => self.text_of(option),
        }
    }

    /// An option's value: its `value`, or its text.
    fn option_value(&self, option: NodeId) -> String {
        match self.attr(option, "value") {
            Some(v) => v.to_owned(),
            None => self.text_of(option),
        }
    }

    /// Opens select `i`: makes its picker, with the keys on `active` (or else the chosen option).
    fn open_select(&mut self, i: usize, active: Option<NodeId>) {
        let s = &self.selects.list[i];
        if s.picker.is_some() || s.list {
            return;
        }
        let (node, chosen) = (s.node, s.chosen());
        let width = self.element_rect(node).map_or(0.0, |r| r.w);
        let style = format!("min-width: {}px", crate::tree::num(width));
        let picker = self.build_element("sprig-picker", &[("style", &style)]);
        let active = active.filter(|a| self.options_of(node).contains(a)).or(chosen);
        // Filled before it joins the page, which takes it in whole.
        let mirrors = self.fill_options(picker, node, active);
        self.tree.append(node, picker);
        self.added(node, picker, false);
        let s = &mut self.selects.list[i];
        s.picker = Some(picker);
        s.mirrors = mirrors;
        s.active = active;
        self.set_state(node, ElementState::OPEN, true);
        // Placed by the update once it's laid out; until then, out of sight.
        self.set_translate(picker, Some((-1e5, -1e5)));
    }

    /// Fills `into`, which isn't on the page or was just made, with a `sprig-option` for each of select `node`'s
    /// options and a `sprig-group` for each group, the keys on `active` and the chosen ones `:checked`. Returns
    /// each option's `sprig-option`.
    fn fill_options(&mut self, into: NodeId, node: NodeId, active: Option<NodeId>) -> Vec<(NodeId, NodeId)> {
        let picker = into;
        let mut mirrors = Vec::new();
        let items: Vec<NodeId> = self.tree.children(node).collect();
        for c in items {
            match self.tag_name(c) {
                Some("option") => mirrors.push((c, self.mirror(picker, c, false, Some(c) == active))),
                Some("optgroup") => {
                    let label = self.attr(c, "label").unwrap_or("").to_owned();
                    let group = self.build_element("sprig-group", &[]);
                    let text = self.tree.create(NodeKind::Text(label.as_str().into()), Span::default());
                    self.tree.append(group, text);
                    self.tree.append(picker, group);
                    let options: Vec<NodeId> = self
                        .tree
                        .children(c)
                        .filter(|&o| self.tag_name(o) == Some("option"))
                        .collect();
                    for o in options {
                        mirrors.push((o, self.mirror(picker, o, true, Some(o) == active)));
                    }
                }
                _ => {}
            }
        }
        let picked = self
            .select_index(node)
            .map(|i| self.selects.list[i].picked.as_slice())
            .unwrap_or(&[]);
        let checked: Vec<NodeId> = mirrors
            .iter()
            .filter(|(o, _)| picked.contains(o))
            .map(|&(_, m)| m)
            .collect();
        for m in checked {
            self.tree
                .get_mut(m)
                .expect("just made")
                .state
                .set(ElementState::CHECKED, true);
        }
        mirrors
    }

    /// Makes `option`'s `sprig-option` at the end of `picker`, which isn't on the page yet.
    fn mirror(&mut self, picker: NodeId, option: NodeId, grouped: bool, active: bool) -> NodeId {
        let mut attrs: Vec<(&str, &str)> = Vec::new();
        match (grouped, active) {
            (true, true) => attrs.push(("class", "grouped active")),
            (true, false) => attrs.push(("class", "grouped")),
            (false, true) => attrs.push(("class", "active")),
            (false, false) => {}
        }
        if self.option_disabled(option) {
            attrs.push(("disabled", ""));
        }
        let label = self.option_label(option);
        let m = self.build_element("sprig-option", &attrs);
        let text = self.tree.create(NodeKind::Text(label.as_str().into()), Span::default());
        self.tree.append(m, text);
        self.tree.append(picker, m);
        m
    }

    /// Puts select `i`'s keys on `option`: its `sprig-option` gets class `active`, scrolled into the picker's view.
    fn set_active(&mut self, i: usize, option: Option<NodeId>) {
        let s = &self.selects.list[i];
        let mirror_of = |o: Option<NodeId>| o.and_then(|o| s.mirrors.iter().find(|(x, _)| *x == o).map(|&(_, m)| m));
        let (was, now) = (mirror_of(s.active), mirror_of(option));
        if let Some(w) = was.filter(|&w| Some(w) != now) {
            self.set_class(w, "active", false);
        }
        if let Some(m) = now {
            self.set_class(m, "active", true);
        }
        let s = &mut self.selects.list[i];
        s.active = option;
        // A list box isn't laid out again for it: it's scrolled now, from the last frame.
        if s.list
            && let Some(m) = now
        {
            self.scroll_into_view(m);
        }
    }

    /// Closes select `i`, dropping its picker.
    fn close_select(&mut self, i: usize) {
        let s = &mut self.selects.list[i];
        let (node, Some(picker)) = (s.node, s.picker.take()) else {
            return;
        };
        s.mirrors.clear();
        s.active = None;
        let _ = self.remove(picker);
        self.set_state(node, ElementState::OPEN, false);
    }

    /// Closes the open selects a press at `node` (or on nothing) isn't in.
    pub(crate) fn close_selects_outside(&mut self, node: Option<NodeId>) {
        for i in 0..self.selects.list.len() {
            let s = &self.selects.list[i];
            if s.picker.is_some() && !node.is_some_and(|n| n == s.node || self.tree.is_inside(n, s.node)) {
                self.close_select(i);
            }
        }
    }

    /// Places each open select's picker under it, or over it when there's no room below and there is above, kept
    /// in the viewport. Returns whether one moved, for the update to paint again.
    pub(crate) fn place_pickers(&mut self) -> bool {
        let Some(view) = self.current().map(|f| (f.viewport.width, f.viewport.height)) else {
            return false;
        };
        let mut moved = false;
        for i in 0..self.selects.list.len() {
            let s = &self.selects.list[i];
            let (node, Some(picker)) = (s.node, s.picker) else {
                continue;
            };
            let (Some(at), Some(drawn)) = (self.drawn_rect(node), self.drawn_rect(picker)) else {
                continue;
            };
            let (tx, ty) = self.translate(picker).unwrap_or((0.0, 0.0));
            let origin = (drawn.x - tx, drawn.y - ty);
            let x = at.x.min(view.0 - drawn.w).max(0.0);
            let below = at.bottom();
            let y = if below + drawn.h > view.1 && at.y - drawn.h >= 0.0 {
                at.y - drawn.h
            } else {
                below.min(view.1 - drawn.h).max(0.0)
            };
            moved |= self.set_translate(picker, Some(((x - origin.0).round(), (y - origin.1).round())));
        }
        moved
    }

    /// A select's value: its chosen option's `value`, or else its text.
    pub(crate) fn select_value(&self, node: NodeId) -> Option<&str> {
        self.selects
            .list
            .iter()
            .find(|s| s.node == node)
            .map(|s| s.value.as_str())
    }

    /// Chooses the first option of select `node` whose value is `value`. Returns whether the choice changed.
    pub(crate) fn set_select_value(&mut self, node: NodeId, value: &str) -> Option<bool> {
        let i = self.select_index(node)?;
        let option = self
            .options_of(node)
            .into_iter()
            .find(|&o| self.option_value(o) == value);
        Some(option.is_some_and(|o| self.choose(i, o)))
    }

    /// The option select `node` has chosen (the first, when it's `multiple`); `None` when it has none or isn't a
    /// select.
    pub fn selected_option(&self, node: NodeId) -> Option<NodeId> {
        self.selects.list.iter().find(|s| s.node == node)?.chosen()
    }

    /// The options select `node` has chosen, in their order: one at most, unless it's `multiple`. Empty when it
    /// isn't a select.
    pub fn selected_options(&self, node: NodeId) -> &[NodeId] {
        self.selects
            .list
            .iter()
            .find(|s| s.node == node)
            .map_or(&[], |s| s.picked.as_slice())
    }

    /// Chooses `option` of the select it's in, as a script would; in a `multiple` select, adds it to those
    /// chosen. Returns whether the choice changed; false too when it isn't an option of a select.
    pub fn select_option(&mut self, option: NodeId) -> bool {
        self.set_option_selected(option, true)
    }

    /// Chooses `option` of the select it's in (`on`) or lets it go, as a script setting its `selected` would:
    /// each option of a `multiple` select on its own. In another, choosing one lets the last go, and letting the
    /// chosen one go does nothing. Returns whether the choice changed; false too when it isn't an option of a
    /// select.
    pub fn set_option_selected(&mut self, option: NodeId, on: bool) -> bool {
        self.select_of_option(option).is_some_and(|i| self.pick(i, option, on))
    }

    /// Whether `option` is chosen; `None` when it isn't an option of a select.
    pub fn option_selected(&self, option: NodeId) -> Option<bool> {
        let i = self.select_of_option(option)?;
        Some(self.selects.list[i].picked.contains(&option))
    }

    /// Whether select `node` is open; `None` when it isn't a select.
    pub fn is_open(&self, node: NodeId) -> Option<bool> {
        Some(self.selects.list.iter().find(|s| s.node == node)?.picker.is_some())
    }

    /// What `user` activating `node` does when it's a select or in one: opens or closes it, or chooses the
    /// option a `sprig-option` stands for (see [`list`] for a list box's). `None` when it's neither, for the caller
    /// to go on up the tree.
    pub(crate) fn activate_select(&mut self, user: User, node: NodeId) -> Option<KeyOutcome> {
        if self.selects.list.is_empty() {
            return None;
        }
        if let Some(i) = self.select_index(node) {
            if self.attr(node, "disabled").is_some() {
                return Some(KeyOutcome::Ignored);
            }
            if self.selects.list[i].list {
                // Its options are its own to click.
            } else if self.selects.list[i].picker.is_some() {
                self.close_select(i);
            } else {
                self.open_select(i, None);
            }
            return Some(KeyOutcome::Pressed);
        }
        let (i, option) = self
            .selects
            .list
            .iter()
            .enumerate()
            .find_map(|(i, s)| s.mirrors.iter().find(|&&(_, m)| m == node).map(|&(o, _)| (i, o)))?;
        if self.option_disabled(option) {
            return Some(KeyOutcome::Pressed);
        }
        if self.selects.list[i].list {
            return Some(self.list_click(user, i, option));
        }
        let changed = self.choose(i, option);
        self.close_select(i);
        let select = self.selects.list[i].node;
        Some(if changed {
            KeyOutcome::Edited(select)
        } else {
            KeyOutcome::Pressed
        })
    }

    /// What a key of `user`'s (with Shift, `shift`) does to the select `node` that has their focus. `None` when
    /// the key isn't the select's: Tab closes it and goes on to move the focus.
    pub(crate) fn select_key(&mut self, user: User, node: NodeId, key: Key, shift: bool) -> Option<KeyOutcome> {
        let i = self.select_index(node)?;
        if self.attr(node, "disabled").is_some() {
            return None;
        }
        if self.selects.list[i].list {
            return self.list_key(user, i, key, shift);
        }
        let open = self.selects.list[i].picker.is_some();
        let options: Vec<NodeId> = self
            .options_of(node)
            .into_iter()
            .filter(|&o| !self.option_disabled(o))
            .collect();
        let from = if open {
            self.selects.list[i].active
        } else {
            self.selects.list[i].chosen()
        };
        let at = from.and_then(|f| options.iter().position(|&o| o == f));
        let to = match key {
            Key::Tab => {
                self.close_select(i);
                return None;
            }
            Key::Escape if open => {
                self.close_select(i);
                return Some(KeyOutcome::Pressed);
            }
            Key::Enter | Key::Space if open => {
                let active = self.selects.list[i].active.filter(|a| options.contains(a));
                let changed = active.is_some_and(|a| self.choose(i, a));
                self.close_select(i);
                return Some(if changed {
                    KeyOutcome::Edited(node)
                } else {
                    KeyOutcome::Pressed
                });
            }
            Key::Enter | Key::Space => {
                self.open_select(i, None);
                return Some(KeyOutcome::Pressed);
            }
            Key::Up | Key::Left => at.map_or(options.len().checked_sub(1), |a| Some(a.saturating_sub(1))),
            Key::Down | Key::Right => at.map_or(Some(0), |a| Some((a + 1).min(options.len().saturating_sub(1)))),
            Key::Home => Some(0),
            Key::End => options.len().checked_sub(1),
            _ => return None,
        };
        let Some(&to) = to.and_then(|t| options.get(t)) else {
            return Some(KeyOutcome::Pressed);
        };
        if open {
            self.set_active(i, Some(to));
            return Some(KeyOutcome::Pressed);
        }
        Some(if self.choose(i, to) {
            KeyOutcome::Edited(node)
        } else {
            KeyOutcome::Pressed
        })
    }
}

#[cfg(test)]
mod tests;
