//! List boxes, with one choice or many, and tables: headings that sort and size their columns over rows of
//! cells, only those in view built.

use sprig_components::{Column, Sort, column_width, list_key, select_click, write_cell_style, write_column_widths};
use sprig_document::{FocusFrom, Key};

use crate::{Kind, Response, Ui, shown_part};

/// A table row's height before the first is drawn to measure.
const ROW: f32 = 24.0;

/// A key that went to a list box: the key, whether Shift was held, and the row it went to (if it went to one).
type ListKey = (Key, bool, Option<usize>);

impl Ui<'_> {
    /// A list box of `items`, setting `current` to the index of the one clicked, or that Up, Down, Home or End
    /// moves to; none is chosen while `current` is past the end.
    #[track_caller]
    pub fn list_box<S: AsRef<str>>(&mut self, label: &str, current: &mut usize, items: &[S]) -> Response {
        let start = *current;
        let s = self.list_rows(label, items, |i| i == *current);
        let (clicked, key) = self.list_input(s);
        if let Some(i) = clicked {
            *current = i;
        }
        if let Some((key, _, at)) = key
            && let Some(to) = list_key(key, at.or(Some(*current).filter(|&c| c < items.len())), items.len())
        {
            *current = to;
            self.focus_row(s, to);
        }
        let cur = *current;
        self.mark_rows(s, |i| i == cur);
        self.response(s, false, *current != start)
    }

    /// A list box of `items` with any number chosen, `selected` holding a flag for each: a click chooses one
    /// alone, Ctrl (or Command) and a click turns one over, and Shift and a click chooses the run from the one
    /// last clicked. Up, Down, Home and End move the choice, and with Shift extend it.
    #[track_caller]
    pub fn list_box_multi<S: AsRef<str>>(&mut self, label: &str, selected: &mut [bool], items: &[S]) -> Response {
        let s = self.list_rows(label, items, |i| selected.get(i).copied().unwrap_or(false));
        let (clicked, key) = self.list_input(s);
        // The row last clicked without Shift, kept as one more than it (0 for none).
        let mut anchor = self.stored(s).pick.checked_sub(1).map(|a| a as usize);
        let mods = self.modifiers();
        let mut changed = false;
        if let Some(i) = clicked {
            changed |= select_click(selected, &mut anchor, i, mods.ctrl || mods.meta, mods.shift);
        }
        if let Some((key, shift, at)) = key
            && let Some(to) = list_key(key, at, items.len())
        {
            changed |= select_click(selected, &mut anchor, to, false, shift);
            self.focus_row(s, to);
        }
        self.stored(s).pick = anchor.map_or(0, |a| a as u64 + 1);
        self.mark_rows(s, |i| selected.get(i).copied().unwrap_or(false));
        self.response(s, false, changed)
    }

    /// A list box's rows, each chosen as `on` says.
    #[track_caller]
    fn list_rows<S: AsRef<str>>(&mut self, label: &str, items: &[S], on: impl Fn(usize) -> bool) -> u32 {
        let s = self.widget(Kind::ListBox, Some(label));
        self.set_label(s, shown_part(label));
        self.inside(s, |ui| {
            for (i, item) in items.iter().enumerate() {
                let item = item.as_ref();
                ui.id(i);
                let o = ui.widget(Kind::Option, Some(item));
                ui.set_label(o, shown_part(item));
                let node = ui.slot(o).node;
                ui.doc.set_class(node, "on", on(i));
            }
        });
        s
    }

    /// The row of list box `s` clicked this frame, and the last key that went to one of its rows (with the row).
    fn list_input(&self, s: u32) -> (Option<usize>, Option<ListKey>) {
        let rows = &self.slot(s).children;
        let clicked = rows.iter().position(|&r| self.slot(r).input.clicks > 0);
        let key = self.cx.keys.iter().rev().find_map(|k| {
            let at = rows.iter().position(|&r| Some(r) == k.slot);
            let mine = at.is_some() || k.slot == Some(s);
            (mine && matches!(k.key, Key::Up | Key::Down | Key::Home | Key::End)).then_some((k.key, k.shift, at))
        });
        (clicked, key)
    }

    /// Moves the focus to list box `s`'s row `i`.
    fn focus_row(&mut self, s: u32, i: usize) {
        if let Some(&r) = self.slot(s).children.get(i) {
            let node = self.slot(r).node;
            self.focus_next(node, FocusFrom::Keyboard, false);
        }
    }

    /// Shows list box `s`'s rows chosen as `on` says, once input changed the choice.
    fn mark_rows(&mut self, s: u32, on: impl Fn(usize) -> bool) {
        for i in 0..self.slot(s).children.len() {
            let node = self.slot(self.slot(s).children[i]).node;
            self.doc.set_class(node, "on", on(i));
        }
    }

    /// A table of `rows` rows under `columns`' headings: `cell` builds each cell in view, given the row and the
    /// column, so a table of a hundred thousand rows costs what a screenful does. A click on a sortable column's
    /// heading sets `sort` (sort the rows by it before the next frame), dragging a heading's edge sets its
    /// column's width, and a press on a row (outside what's built in its cells) sets `selected`. Give it a
    /// height (it fills a panel's body); the columns scroll sideways when they're wider than it.
    #[track_caller]
    pub fn table(
        &mut self,
        id: &str,
        columns: &mut [Column],
        sort: &mut Sort,
        rows: usize,
        selected: &mut Option<usize>,
        mut cell: impl FnMut(&mut Self, usize, usize),
    ) -> Response {
        let t = self.widget(Kind::Table, Some(id));
        let mut changed = false;
        let mut held = false;
        self.inside(t, |ui| {
            let head = ui.widget(Kind::TableHead, None);
            ui.inside(head, |ui| {
                for (i, c) in columns.iter_mut().enumerate() {
                    ui.id(i);
                    let h = ui.widget(Kind::TableHeading, Some(&c.name));
                    ui.set_label(h, shown_part(&c.name));
                    let slot = ui.slot(h);
                    let (node, input, grabbed) = (slot.node, slot.input, slot.held);
                    held |= grabbed;
                    ui.doc.set_class(node, "sortable", c.sortable);
                    ui.doc.set_class(node, "held", grabbed);
                    if input.clicks > 0 && c.sortable {
                        *sort = sort.clicked(i);
                        changed = true;
                    }
                    let st = ui.stored(h);
                    if let Some((x, y)) = input.press {
                        st.grab = Some(((x, y), (c.width, 0.0)));
                    }
                    if let (Some(((x0, _), (w0, _))), Some((x, _))) = (st.grab, input.drag) {
                        let w = column_width(w0, x - x0);
                        if w != c.width {
                            c.width = w;
                            changed = true;
                        }
                    }
                    if input.released {
                        st.grab = None;
                    }
                    ui.cell_style(node, i);
                }
            });
            // The sorted column's arrow, as the clicks left it.
            for i in 0..ui.slot(head).children.len() {
                let node = ui.slot(ui.slot(head).children[i]).node;
                let class = sort.class(i);
                ui.doc.set_class(node, "asc", class == Some("asc"));
                ui.doc.set_class(node, "desc", class == Some("desc"));
            }
            let body = ui.widget(Kind::TableBody, None);
            let node = ui.slot(body).node;
            // The row height and the view, as last drawn.
            let first = ui.slot(body).children.get(1).map(|&c| ui.slot(c).node);
            let line = first.and_then(|n| ui.doc.drawn_rect(n)).map_or(ROW, |r| r.h).max(1.0);
            let view = ui.doc.drawn_rect(node).map_or(0.0, |r| r.h);
            let top = ui.doc.scroll_offset(node).1;
            let from = ((top / line).floor().max(0.0) as usize).min(rows);
            let to = (from + (view / line).ceil() as usize + 2).min(rows);
            ui.inside(body, |ui| {
                ui.space(from as f32 * line);
                for r in from..to {
                    ui.id(r);
                    let row = ui.widget(Kind::TableRow, None);
                    ui.inside(row, |ui| {
                        for c in 0..columns.len() {
                            ui.id(c);
                            let td = ui.widget(Kind::TableCell, None);
                            ui.set_label(td, "");
                            let n = ui.slot(td).node;
                            ui.cell_style(n, c);
                            ui.inside(td, |ui| cell(ui, r, c));
                        }
                    });
                    let pressed = ui.slot(row).input.pressed.is_some()
                        || ui
                            .slot(row)
                            .children
                            .iter()
                            .any(|&c| ui.slot(c).input.pressed.is_some());
                    if pressed && *selected != Some(r) {
                        *selected = Some(r);
                        changed = true;
                    }
                    let n = ui.slot(row).node;
                    ui.doc.set_class(n, "on", *selected == Some(r));
                }
                ui.space((rows - to) as f32 * line);
            });
        });
        let node = self.slot(t).node;
        let mut buf = std::mem::take(&mut self.cx.scratch);
        buf.clear();
        write_column_widths(columns, &mut buf);
        self.doc.set_attr(node, "style", Some(&buf));
        self.cx.scratch = buf;
        let mut r = self.response(t, false, changed);
        r.held |= held;
        r
    }

    /// Gives a table's heading or cell `node` column `i`'s width.
    fn cell_style(&mut self, node: sprig_document::NodeId, i: usize) {
        let mut buf = std::mem::take(&mut self.cx.scratch);
        buf.clear();
        write_cell_style(i, &mut buf);
        self.doc.set_attr(node, "style", Some(&buf));
        self.cx.scratch = buf;
    }
}
