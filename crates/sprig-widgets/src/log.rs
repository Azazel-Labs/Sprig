//! Log and console panels: any number of lines, only those in view built.

use std::cell::Cell;
use std::rc::Rc;

use sprig_bind::Var;
use sprig_components::{self as c, Level};
use sprig_document::{Document, NodeId, VirtualList};

use crate::Ui;

impl Ui {
    /// A log of `lines`, each written by `show` into the text it's given, which returns its level (its color):
    /// only the lines in view are built ([`VirtualList`]), so a log of a hundred thousand lines costs what a
    /// screenful does. It keeps to the end as lines come while it's scrolled to the end. Give it a height (it
    /// fills a panel's body); its rows are made at the first update after it's drawn.
    pub fn log<T: 'static>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        lines: &Var<Vec<T>>,
        show: impl Fn(&T, &mut String) -> Level + 'static,
    ) -> NodeId {
        let node = self.component(doc, parent, &c::LOG).node;
        self.component(doc, node, &c::LOG_LINE);
        let changed = Rc::new(Cell::new(true));
        let (ch, l) = (changed.clone(), lines.clone());
        self.effect(doc, move |_| {
            l.with(|_| ());
            ch.set(true);
        });
        let lines = lines.clone();
        let mut list: Option<VirtualList> = None;
        let (mut stick, mut last_top) = (true, 0.0f32);
        let mut buf = String::new();
        self.tick(move |doc| {
            if list.is_none() {
                let Ok(made) = VirtualList::new(doc, node, lines.with(Vec::len)) else {
                    return;
                };
                list = Some(made);
                changed.set(true);
            }
            let Some(list) = list.as_mut() else { return };
            let line = list.row_height().max(1.0);
            let top = doc.scroll_offset(node).1;
            let end = doc.scroll_range(node).map(|r| r.1);
            // Kept to the end while scrolled to it, and while it was kept there and nothing scrolled it up since
            // (its end grows an update after lines come, as it's laid out).
            stick = end.is_some_and(|e| top >= e - line * 0.5) || (stick && top >= last_top - 0.5);
            let count = lines.with(Vec::len);
            if changed.replace(false) {
                list.set_count(doc, count);
                list.refresh();
            }
            if stick {
                let view = doc.element_rect(node).map_or(0.0, |r| r.h);
                doc.scroll_to(node, (0.0, (count as f32 * line - view).max(0.0)));
            }
            last_top = doc.scroll_offset(node).1;
            lines.with(|l| {
                list.sync(doc, |doc, row, i| {
                    let Some(item) = l.get(i) else { return };
                    buf.clear();
                    let level = show(item, &mut buf);
                    if let Some(&t) = row.texts.first() {
                        doc.set_text(t, &buf);
                    }
                    for other in Level::ALL {
                        doc.set_class(row.node, other.class(), other == level);
                    }
                });
            });
        });
        node
    }
}
