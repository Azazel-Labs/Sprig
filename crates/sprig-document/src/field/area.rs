//! Text areas: a `<textarea>` is a text field over several lines. Its value wraps in its `sprig-text` box
//! (`white-space: pre-wrap`), and the textarea itself is the scroll container that keeps the caret in view, so
//! the wheel and a scroll bar scroll it as they do any box. Its text in markup is its starting value: kept in a
//! hidden `sprig-default` box, which copies of it take along, and which text put into it later goes to (the value
//! follows it until a user edits). Enter types a line break, and Up and Down move the caret a line, out to the
//! text's start or end on its first or last line, and then let the focus move on.

use sprig_dom::{NodeId, NodeKind, Span};

use super::lines::Rows;
use super::{Field, Marks, USER_COUNT, push_clean};
use crate::Document;
use crate::focus::{KeyOutcome, User};

/// The boxes a text area makes in itself, which aren't content of its.
const PARTS: [&str; 5] = [
    "sprig-default",
    "sprig-text",
    "sprig-caret",
    "sprig-selection",
    "sprig-preedit",
];

impl Document {
    /// Makes each `textarea` in `root`'s subtree a text field: its content moves into a `sprig-default` box (a
    /// copy's is already there), and its value is that text.
    pub(super) fn find_areas(&mut self, root: NodeId) {
        let Some(tag) = self.atoms.get("textarea") else { return };
        let areas: Vec<NodeId> = self
            .tree
            .descendants(root)
            .filter(|&n| self.tree.element(n).is_some_and(|e| e.tag == tag))
            .collect();
        for node in areas {
            let kept = self
                .tree
                .node(node)
                .first_child()
                .filter(|&c| self.tag_name(c) == Some("sprig-default"));
            let children: Vec<NodeId> = self.tree.children(node).filter(|&c| Some(c) != kept).collect();
            let default = match kept {
                // A copy: its boxes are made afresh, as an input's are.
                Some(d) => {
                    for c in children {
                        self.tree.remove(c);
                    }
                    d
                }
                None => {
                    let d = self.new_element(node, "sprig-default", &[]);
                    // Appending moves it.
                    for c in children {
                        self.tree.append(d, c);
                    }
                    d
                }
            };
            let mut value = String::new();
            push_clean(&mut value, &self.text_inside(default), usize::MAX, true);
            let inner = self.new_element(node, "sprig-text", &[]);
            let text = self.tree.create(NodeKind::Text("".into()), Span::default());
            self.tree.append(inner, text);
            self.fields.list.push(Field::new(node, inner, text, value, true));
            self.fields.areas += 1;
            let i = self.fields.list.len() - 1;
            self.refresh(i);
        }
    }

    /// Whether `node` is a text area.
    pub(crate) fn is_area(&self, node: NodeId) -> bool {
        self.field_index(node).is_some_and(|i| self.fields.list[i].multiline)
    }

    /// Types a line break over `user`'s selection in text area `field` (Enter).
    pub(super) fn type_line_break(&mut self, user: User, field: NodeId) -> KeyOutcome {
        let Some(e) = self.selection(user) else {
            return KeyOutcome::Ignored;
        };
        if self.replace(
            user,
            e.range(),
            "
",
        ) {
            KeyOutcome::Edited(field)
        } else {
            KeyOutcome::Caret(field)
        }
    }

    /// The text of the text nodes in `node`'s subtree, in order.
    fn text_inside(&self, node: NodeId) -> String {
        let mut out = String::new();
        for n in self.tree.descendants(node) {
            if let NodeKind::Text(t) = &self.tree.node(n).kind {
                out.push_str(t);
            }
        }
        out
    }

    /// Takes in `node` added under a text area, or its text changed: a change to the area's starting value, for
    /// the next update to take in. What the area makes in itself isn't one.
    pub(crate) fn area_content_changed(&mut self, node: NodeId) {
        if self.fields.areas == 0 || self.fields.areas_stale {
            return;
        }
        for n in std::iter::once(node).chain(self.tree.ancestors(node)) {
            if self.tag_name(n).is_some_and(|t| PARTS[1..].contains(&t)) {
                return;
            }
            if let Some(i) = self.field_index(n) {
                self.fields.areas_stale |= self.fields.list[i].multiline;
                return;
            }
        }
    }

    /// Takes in what [`Document::area_content_changed`] noted: content put straight into a text area moves into
    /// its `sprig-default` box, and an area nobody has edited shows its starting value again.
    pub(crate) fn sync_areas(&mut self) {
        if !std::mem::take(&mut self.fields.areas_stale) {
            return;
        }
        for i in 0..self.fields.list.len() {
            let f = &self.fields.list[i];
            if !f.multiline {
                continue;
            }
            let (node, inner, dirty) = (f.node, f.inner, f.dirty);
            let Some(default) = self
                .tree
                .children(node)
                .find(|&c| self.tag_name(c) == Some("sprig-default"))
            else {
                continue;
            };
            let stray: Vec<NodeId> = self
                .tree
                .children(node)
                .filter(|&c| c != default && c != inner)
                .collect();
            for c in stray {
                let _ = self.move_node(c, default, None);
            }
            if !dirty {
                let mut value = String::new();
                push_clean(&mut value, &self.text_inside(default), usize::MAX, true);
                self.set_value(node, &value);
                if let Some(f) = self.fields.list.get_mut(i) {
                    f.dirty = false;
                }
            }
        }
    }

    /// Makes the boxes a user's caret and selection need in a text area: one more selection box for a whole
    /// line's band and one for the last line's start, as a selection over several lines is drawn.
    pub(super) fn more_marks(&mut self, i: usize, user: &str) -> Option<[NodeId; 2]> {
        let f = &self.fields.list[i];
        if !f.multiline {
            return None;
        }
        let inner = f.inner;
        let a = self.new_element(inner, "sprig-selection", &[("data-user", user)]);
        let b = self.new_element(inner, "sprig-selection", &[("data-user", user)]);
        Some([a, b])
    }

    /// The byte of text area `i`'s value nearest point (`x`, `y`) of its text box, from the box's corner.
    pub(super) fn area_byte_at(&self, i: usize, x: f32, y: f32) -> Option<usize> {
        let (frame, _) = self.current.as_ref()?;
        let f = &self.fields.list[i];
        let rows = Rows::of(&frame.layout, f.inner)?;
        let at = rows.byte_in_row(rows.row_at(y), x);
        Some(Self::value_at(f, at))
    }

    /// Where the caret at byte `at` of text area `i`'s value goes a line up or down (`down`), as near its x as
    /// that line has; `None` from the first line up or the last down.
    pub(super) fn area_vertical(&self, i: usize, at: usize, down: bool) -> Option<usize> {
        let (frame, _) = self.current.as_ref()?;
        let f = &self.fields.list[i];
        let rows = Rows::of(&frame.layout, f.inner)?;
        let shown = Self::shown_at(f, at);
        let row = rows.row_of(shown);
        let to = if down { row + 1 } else { row.checked_sub(1)? };
        if to >= rows.count() {
            return None;
        }
        let (x, _, _) = rows.caret(shown);
        Some(Self::value_at(f, rows.byte_in_row(to, x)))
    }

    /// The start (or the `end`) of the line byte `at` of text area `i`'s value is on.
    pub(super) fn area_line_edge(&self, i: usize, at: usize, end: bool) -> usize {
        let f = &self.fields.list[i];
        let Some(rows) = self.current.as_ref().and_then(|(fr, _)| Rows::of(&fr.layout, f.inner)) else {
            return if end { f.value.len() } else { 0 };
        };
        let row = rows.row_of(Self::shown_at(f, at));
        let b = if end { rows.row_end(row) } else { rows.get(row).start };
        Self::value_at(f, b)
    }

    /// Places text area `i`'s marks: each editing user's caret on its line, their selection as up to three
    /// boxes (the first line's end, the whole lines between, the last line's start), and a composition's
    /// underline. Scrolls the area to keep the caret that last moved in view. Returns whether any moved, and
    /// whether a caret did.
    pub(super) fn place_area(&mut self, i: usize) -> (bool, bool) {
        let Some((frame, _)) = self.current.as_ref() else {
            return (false, false);
        };
        let layout = &frame.layout;
        let f = &self.fields.list[i];
        let (Some(rows), Some(inner_box), Some(area_box)) =
            (Rows::of(layout, f.inner), layout.box_of(f.inner), layout.box_of(f.node))
        else {
            return (false, false);
        };
        let width = inner_box.content_box().w;
        let inner_height = inner_box.padding_box().h;
        // How far the text box is down the area's scrolled content, and how much of it the area shows.
        let offset = inner_box.padding_box().y - area_box.padding_box().y;
        let shown_height = area_box.padding_box().h;
        let mut places: [Option<[(f32, f32, f32); 2]>; USER_COUNT] = [None; USER_COUNT];
        let mut carets: [Option<(f32, f32, f32)>; USER_COUNT] = [None; USER_COUNT];
        let p = &f.preedit;
        let mut underline = None;
        if let Some(pu) = p.user {
            let start = Self::shown_at(f, p.at);
            let (x0, top, h) = rows.caret(start);
            let (x1, _, _) = rows.caret(start + p.text.len());
            underline = Some((x0, x1.max(x0), top + h - inner_height));
            carets[pu.index()] = Some(rows.caret(start + p.cursor.1));
        }
        for (u, e) in self.fields.edits.iter().enumerate() {
            let Some(e) = e.filter(|e| e.field == f.node) else {
                continue;
            };
            if carets[u].is_none() {
                carets[u] = Some(rows.caret(Self::shown_at(f, e.caret)));
            }
            let r = e.range();
            if !r.is_empty() {
                places[u] = Some([
                    rows.caret(Self::shown_at(f, r.start)),
                    rows.caret(Self::shown_at(f, r.end)),
                ]);
            }
        }
        let node = f.node;
        let reveal = f.reveal.then(|| f.follow.and_then(|u| carets[u.index()])).flatten();
        let (marks, mark) = (f.marks, f.preedit.mark);
        self.fields.list[i].reveal = false;
        let mut moved = false;
        if let Some((_, top, h)) = reveal {
            let (sx, sy) = self.scroll_offset(node);
            let (top, bottom) = (offset + top, offset + top + h);
            if top < sy {
                moved |= self.scroll_to(node, (sx, top));
            } else if bottom > sy + shown_height {
                moved |= self.scroll_to(node, (sx, bottom - shown_height));
            }
        }
        if let Some(m) = mark {
            if let Some((x0, x1, y)) = underline {
                moved |= self.set_translate(m, Some((x0, y)));
                let style = format!("width: {}px", x1 - x0);
                moved |= self.set_attr(m, "style", Some(&style));
            }
            moved |= self.set_class(m, "on", underline.is_some());
        }
        let mut caret_moved = false;
        for u in 0..USER_COUNT {
            let Some((x, top, h)) = carets[u] else { continue };
            self.fields.list[i].carets[u] = x.round();
            self.fields.list[i].rows[u] = (top, h);
            let Some(m) = marks[u] else { continue };
            caret_moved |= self.set_translate(m.caret, Some((x.round(), top)));
            moved |= self.set_attr(m.caret, "style", Some(&format!("height: {h}px")));
            moved |= self.place_selection(m, places[u], width);
        }
        (moved || caret_moved, caret_moved)
    }

    /// Draws a user's selection in a text area, from its start to its end (each a caret's x, top and height):
    /// on one line, one box; over several, the first line's end, the lines between and the last line's start.
    fn place_selection(&mut self, m: Marks, place: Option<[(f32, f32, f32); 2]>, width: f32) -> bool {
        let more = m.more.unwrap_or([m.selection; 2]);
        let mut boxes: [Option<(f32, f32, f32, f32)>; 3] = [None; 3];
        if let Some([(x0, t0, h0), (x1, t1, h1)]) = place {
            if t1 <= t0 {
                boxes[0] = Some((x0, t0, x1 - x0, h0));
            } else {
                boxes[0] = Some((x0, t0, (width - x0).max(0.0), h0));
                let band = t1 - (t0 + h0);
                if band > 0.5 {
                    boxes[1] = Some((0.0, t0 + h0, width, band));
                }
                boxes[2] = Some((0.0, t1, x1, h1));
            }
        }
        let mut moved = false;
        for (n, b) in [m.selection, more[0], more[1]].into_iter().zip(boxes) {
            if let Some((x, y, w, h)) = b.filter(|b| b.2 > 0.0) {
                moved |= self.set_translate(n, Some((x, y)));
                moved |= self.set_attr(n, "style", Some(&format!("width: {w}px; height: {h}px")));
                moved |= self.set_class(n, "on", true);
            } else {
                moved |= self.set_class(n, "on", false);
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests;
