//! List boxes, with one choice or many, and tables: headings that sort and size their columns over rows of
//! text, only those in view built.

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

use sprig_bind::Var;
use sprig_components::{
    self as c, Column, Sort, column_width, list_key, select_click, write_cell_style, write_column_widths,
};
use sprig_document::{Document, Event, EventKind, FocusFrom, Key, NodeId, VirtualList};

use crate::basic::set_label;
use crate::{Reply, Ui};

/// What a table shows and what its user sets: its columns (their widths change as their edges are dragged),
/// the column it's sorted by, and the row chosen (an index into its rows, wherever the sort shows it).
#[derive(Clone)]
pub struct TableVars {
    pub columns: Var<Vec<Column>>,
    pub sort: Var<Sort>,
    pub selected: Var<Option<usize>>,
}

impl TableVars {
    /// A table's values for `columns`, unsorted, with no row chosen.
    pub fn new(ui: &Ui, columns: Vec<Column>) -> TableVars {
        TableVars {
            columns: ui.var(columns),
            sort: ui.var(Sort::default()),
            selected: ui.var(None),
        }
    }
}

/// What Up, Down, Home or End on a list box does, given whether Shift was held and the row it went to (if one):
/// the row it moves to.
type ListKeyFn = dyn Fn(Key, bool, Option<usize>) -> Option<usize>;

impl Ui {
    /// A list box of `items`, setting `current` to the index of the one clicked, or that Up, Down, Home or End
    /// moves to; none is chosen while `current` is past the end.
    pub fn list_box<S: AsRef<str>>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        current: &Var<usize>,
        items: &[S],
    ) -> NodeId {
        let len = items.len();
        let cur = current.clone();
        let (node, rows) = self.list_rows(doc, parent, label, items, move |i| cur.get() == i);
        let cur = current.clone();
        let click = move |_: &mut Document, i: usize, _: &Event| cur.set(i);
        let cur = current.clone();
        let key: Rc<ListKeyFn> = Rc::new(move |key, _, at| {
            let to = list_key(key, at.or(Some(cur.peek()).filter(|&c| c < len)), len)?;
            cur.set(to);
            Some(to)
        });
        self.list_input(node, &rows, click, key);
        node
    }

    /// A list box of `items` with any number chosen, `selected` holding a flag for each: a click chooses one
    /// alone, Ctrl (or Command) and a click turns one over, and Shift and a click chooses the run from the one
    /// last clicked. Up, Down, Home and End move the choice, and with Shift extend it.
    pub fn list_box_multi<S: AsRef<str>>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        selected: &Var<Vec<bool>>,
        items: &[S],
    ) -> NodeId {
        let len = items.len();
        let sel = selected.clone();
        let (node, rows) = self.list_rows(doc, parent, label, items, move |i| {
            sel.with(|s| s.get(i).copied().unwrap_or(false))
        });
        // The row last clicked without Shift.
        let anchor = Rc::new(Cell::new(None::<usize>));
        let choose = {
            let (sel, anchor) = (selected.clone(), anchor.clone());
            move |i: usize, ctrl: bool, shift: bool| {
                let mut s = sel.peek();
                s.resize(len, false);
                let mut a = anchor.get();
                let changed = select_click(&mut s, &mut a, i, ctrl, shift);
                anchor.set(a);
                if changed {
                    sel.set(s);
                }
            }
        };
        let ch = choose.clone();
        let click = move |doc: &mut Document, i: usize, e: &Event| {
            let m = doc.modifiers(e.user);
            ch(i, m.ctrl || m.meta, m.shift);
        };
        let key: Rc<ListKeyFn> = Rc::new(move |key, shift, at| {
            let to = list_key(key, at, len)?;
            choose(to, false, shift);
            Some(to)
        });
        self.list_input(node, &rows, click, key);
        node
    }

    /// A list box's rows, each chosen while `on` says so: the list box, and its rows.
    fn list_rows<S: AsRef<str>>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        items: &[S],
        on: impl Fn(usize) -> bool + 'static,
    ) -> (NodeId, Rc<[NodeId]>) {
        let made = self.component(doc, parent, &c::LIST_BOX);
        set_label(doc, &made, label);
        let list = made.body.expect("a list box has a list");
        let on = Rc::new(on);
        let mut rows = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let row = self.component(doc, list, &c::OPTION);
            set_label(doc, &row, item.as_ref());
            let on = on.clone();
            self.bind_class(doc, row.node, "on", move || on(i));
            rows.push(row.node);
        }
        (list, rows.into())
    }

    /// Clicks on a list box's rows run `click` with the row, and Up, Down, Home and End on it (or a row) run
    /// `key`, focusing the row it returns.
    fn list_input(
        &mut self,
        list: NodeId,
        rows: &Rc<[NodeId]>,
        click: impl Fn(&mut Document, usize, &Event) + 'static,
        key: Rc<ListKeyFn>,
    ) {
        let click = Rc::new(click);
        for (i, &row) in rows.iter().enumerate() {
            let click = click.clone();
            self.on(row, move |doc, e| {
                if e.kind == EventKind::Activated && e.node == row {
                    click(doc, i, e);
                    Reply::Handled
                } else {
                    Reply::Unhandled
                }
            });
        }
        let (rows, shared) = (rows.clone(), self.shared.clone());
        self.on(list, move |_, e| {
            let EventKind::Key { key: k, shift } = e.kind else {
                return Reply::Unhandled;
            };
            if !matches!(k, Key::Up | Key::Down | Key::Home | Key::End) {
                return Reply::Unhandled;
            }
            let at = rows.iter().position(|&r| r == e.node);
            if let Some(to) = key(k, shift, at)
                && let Some(&r) = rows.get(to)
            {
                shared.focus_next(e.user, r, FocusFrom::Keyboard, false);
            }
            Reply::Handled
        });
    }

    /// A table of `rows` under `vars`' columns, each cell's text written by `cell` (given the row and the
    /// column): only the rows in view are built ([`VirtualList`]), so a table of a hundred thousand rows costs
    /// what a screenful does. A click on a sortable column's heading sets `vars.sort`, and the rows show in the
    /// order `compare` (given two rows and the column) puts them; dragging a heading's edge sets its column's
    /// width; a press on a row sets `vars.selected` to its index in `rows`. Give it a height (it fills a panel's
    /// body); the columns scroll sideways when they're wider than it. Its rows are made at the first update
    /// after it's drawn.
    pub fn table<T: 'static>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        rows: &Var<Vec<T>>,
        vars: &TableVars,
        cell: impl Fn(&T, usize, &mut String) + 'static,
        compare: impl Fn(&T, &T, usize) -> Ordering + 'static,
    ) -> NodeId {
        let table = self.component(doc, parent, &c::TABLE).node;
        let cols = vars.columns.clone();
        let mut buf = String::new();
        self.effect(doc, move |doc| {
            buf.clear();
            cols.with(|c| write_column_widths(c, &mut buf));
            doc.set_attr(table, "style", Some(&buf));
        });
        let head = self.component(doc, table, &c::TABLE_HEAD).node;
        let count = vars.columns.with(Vec::len);
        let mut style = String::new();
        for i in 0..count {
            self.heading(doc, head, i, vars);
        }
        // The body, and the template of its rows.
        let body = self.component(doc, table, &c::TABLE_BODY).node;
        let template = self.component(doc, body, &c::TABLE_ROW).node;
        for i in 0..count {
            let td = self.component(doc, template, &c::TABLE_CELL).node;
            style.clear();
            write_cell_style(i, &mut style);
            doc.set_attr(td, "style", Some(&style));
        }

        let list: Rc<RefCell<Option<VirtualList>>> = Rc::new(RefCell::new(None));
        // The rows in the order they show.
        let order: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new(Vec::new()));
        // A press on a row chooses it.
        let (l, o, sel) = (list.clone(), order.clone(), vars.selected.clone());
        self.on(body, move |doc, e| {
            if !matches!(e.kind, EventKind::Press { .. }) {
                return Reply::Unhandled;
            }
            let Some(i) = l.borrow().as_ref().and_then(|l| l.item_at(doc, e.node)) else {
                return Reply::Unhandled;
            };
            if let Some(&r) = o.borrow().get(i) {
                sel.set(Some(r));
            }
            Reply::Unhandled
        });
        // The rows or the sort changed: sort again; the choice changed: show it.
        let (resort, rebind) = (Rc::new(Cell::new(true)), Rc::new(Cell::new(true)));
        let (rs, r, s) = (resort.clone(), rows.clone(), vars.sort.clone());
        self.effect(doc, move |_| {
            r.with(|_| ());
            s.with(|_| ());
            rs.set(true);
        });
        let (rb, sel) = (rebind.clone(), vars.selected.clone());
        self.effect(doc, move |_| {
            sel.with(|_| ());
            rb.set(true);
        });
        let (rows, sort, selected) = (rows.clone(), vars.sort.clone(), vars.selected.clone());
        let mut texts = Vec::with_capacity(count);
        let mut buf = String::new();
        self.tick(move |doc| {
            let mut list = list.borrow_mut();
            if list.is_none() {
                let Ok(made) = VirtualList::new(doc, body, rows.with(Vec::len)) else {
                    return;
                };
                *list = Some(made);
            }
            let Some(list) = list.as_mut() else { return };
            let mut order = order.borrow_mut();
            rows.with(|r| {
                if resort.replace(false) {
                    order.clear();
                    order.extend(0..r.len());
                    let s = sort.peek();
                    if let Some(col) = s.column {
                        order.sort_by(|&a, &b| s.order(compare(&r[a], &r[b], col)));
                    }
                    list.set_count(doc, r.len());
                    rebind.set(true);
                }
                if rebind.replace(false) {
                    list.refresh();
                }
                let chosen = selected.peek();
                list.sync(doc, |doc, row, i| {
                    let Some(item) = order.get(i).and_then(|&o| r.get(o).map(|t| (o, t))) else {
                        return;
                    };
                    cell_texts(doc, row.node, &mut texts);
                    for (c, &t) in texts.iter().enumerate() {
                        buf.clear();
                        cell(item.1, c, &mut buf);
                        doc.set_text(t, &buf);
                    }
                    doc.set_class(row.node, "on", chosen == Some(item.0));
                });
            });
        });
        table
    }

    /// Table column `i`'s heading: a click sorts by it (when it's sortable), and dragging its edge sizes it.
    fn heading(&mut self, doc: &mut Document, head: NodeId, i: usize, vars: &TableVars) {
        let made = self.component(doc, head, &c::TABLE_HEADING);
        let node = made.node;
        let name = vars.columns.with(|c| c[i].name.clone());
        set_label(doc, &made, &name);
        let mut style = String::new();
        write_cell_style(i, &mut style);
        doc.set_attr(node, "style", Some(&style));
        let cols = vars.columns.clone();
        self.bind_class(doc, node, "sortable", move || {
            cols.with(|c| c.get(i).is_some_and(|c| c.sortable))
        });
        let s = vars.sort.clone();
        self.bind_class(doc, node, "asc", move || s.get().class(i) == Some("asc"));
        let s = vars.sort.clone();
        self.bind_class(doc, node, "desc", move || s.get().class(i) == Some("desc"));
        // Sorting.
        let name_button = doc.tree().children(node).find(|&n| doc.tree().element(n).is_some());
        if let Some(button) = name_button {
            let (cols, sort) = (vars.columns.clone(), vars.sort.clone());
            self.on(button, move |_, e| {
                if e.kind != EventKind::Activated || e.node != button {
                    return Reply::Unhandled;
                }
                if cols.with(|c| c.get(i).is_some_and(|c| c.sortable)) {
                    sort.set(sort.peek().clicked(i));
                }
                Reply::Handled
            });
        }
        // Sizing.
        let Some(grip) = made.handle else { return };
        let held = self.var(false);
        let h = held.clone();
        self.bind_class(doc, node, "held", move || h.get());
        let cols = vars.columns.clone();
        let grab: Cell<Option<(f32, f32)>> = Cell::new(None);
        self.on(grip, move |_, e| match e.kind {
            EventKind::Press { x, .. } => {
                grab.set(cols.with(|c| c.get(i).map(|c| (x, c.width))));
                held.set(true);
                Reply::Handled
            }
            EventKind::Drag { x, .. } => {
                let Some((x0, w0)) = grab.get() else {
                    return Reply::Unhandled;
                };
                let w = column_width(w0, x - x0);
                if cols.with(|c| c.get(i).is_some_and(|c| c.width != w)) {
                    cols.update(|c| c[i].width = w);
                }
                Reply::Handled
            }
            EventKind::Release => {
                grab.set(None);
                held.set(false);
                Reply::Unhandled
            }
            _ => Reply::Unhandled,
        });
    }
}

/// The text node of each cell of table row `row`, into `out`.
fn cell_texts(doc: &Document, row: NodeId, out: &mut Vec<NodeId>) {
    out.clear();
    let tree = doc.tree();
    for td in tree.children(row).filter(|&n| tree.element(n).is_some()) {
        let label = tree.children(td).find(|&n| tree.element(n).is_some());
        if let Some(t) = label.and_then(|l| {
            tree.children(l)
                .find(|&n| tree.get(n).is_some_and(|n| n.text().is_some()))
        }) {
            out.push(t);
        }
    }
}
