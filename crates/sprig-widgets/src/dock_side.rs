//! A dock's hidden stacks: their tabs along the dock's sides, and the flyouts that slide out showing them.

use std::cell::Cell;
use std::fmt::Write;
use std::rc::Rc;

use sprig_components::dock::{Dock, DockLayout, Side};
use sprig_components::{self as c, Edge, FLYOUT_HOVER_FRAMES, FLYOUT_LEAVE_FRAMES, FLYOUT_SLIDE_FRAMES};
use sprig_document::{Document, ElementState, EventKind, Key, NodeId, Rect};

use crate::basic::set_label;
use crate::dock::{Frame, drag_float, shown_part};
use crate::popups::contains;
use crate::{Reply, Ui};

/// The least a flyout is sized across.
const FLYOUT_MIN: f32 = 80.0;

impl Frame {
    /// The strips of hidden tabs along the dock's sides, and each hidden stack's flyout.
    #[track_caller]
    pub(crate) fn sides(&self, ui: &mut Ui, doc: &mut Document, now: &DockLayout) {
        let collapsed = now.collapsed();
        // Which hidden panel is out goes when it's no longer hidden.
        if let Some((name, _)) = self.open.peek()
            && now.collapsed_holding(&name).is_none()
        {
            self.open.set(None);
        }
        let mut strips = Vec::new();
        for side in Side::ALL {
            let has = collapsed.iter().any(|c| c.side == side);
            doc.set_class(self.dock, &format!("side-{}", side.class()), has);
            if has {
                let strip = ui.component(doc, self.dock, &c::DOCK_SIDE);
                doc.set_class(strip.node, side.class(), true);
                strips.push((side, strip));
            }
        }
        // Escape in a strip or a flyout slides it back.
        for &(_, strip) in &strips {
            self.escape_closes(ui, strip.node, None);
        }
        for (k, hidden) in collapsed.iter().enumerate() {
            let (_, strip) = *strips
                .iter()
                .find(|s| s.0 == hidden.side)
                .expect("its side has a strip");
            let rail = strip.body.expect("a side strip has a rail");
            let first = self.count.get();
            let names: Vec<String> = match &hidden.dock {
                Dock::Stack { panels, .. } => panels.clone(),
                Dock::Split { .. } => Vec::new(),
            };
            self.count.set(first + names.len());
            let gap = collapsed[..k].iter().any(|c| c.side == hidden.side);
            let mut tabs = Vec::new();
            for (i, name) in names.iter().enumerate() {
                let tab = ui.component(doc, rail, &c::DOCK_SIDE_TAB);
                set_label(doc, &tab, shown_part(name));
                doc.set_class(tab.node, "gap", gap && i == 0);
                let o = self.open.clone();
                let n = name.clone();
                ui.bind_class(doc, tab.node, "on", move || {
                    o.with(|o| o.as_ref().is_some_and(|(open, _)| *open == n))
                });
                // A click, Enter or Space slides it out to stay, or back if it's out.
                let (o, l, n) = (self.open.clone(), self.layout.clone(), name.clone());
                ui.on_click(tab.node, move |_| {
                    if o.with(|o| o.as_ref().is_some_and(|(open, _)| *open == n)) {
                        o.set(None);
                    } else {
                        show_hidden(&l, &n);
                        o.set(Some((n.clone(), true)));
                    }
                });
                tabs.push(tab.node);
                self.tab_extras(ui, doc, tab.node, strip.node, name);
            }
            self.flyout(ui, doc, k, hidden.side, first, &names, &tabs, strip.node);
        }
    }

    /// Hidden stack `k`'s flyout over the dock from its `side`: its panels' bodies, `names` (numbered from
    /// `first`), a bar that drags the shown one out and pins the stack back, and its inner edge to size it by.
    /// It slides out as [`Frame::open`] says; `tabs` (in `strip`) are its panels' side tabs.
    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    fn flyout(
        &self,
        ui: &mut Ui,
        doc: &mut Document,
        k: usize,
        side: Side,
        first: usize,
        names: &[String],
        tabs: &[NodeId],
        strip: NodeId,
    ) {
        let fly = ui.component(doc, self.dock, &c::DOCK_FLYOUT).node;
        doc.set_class(fly, side.class(), true);
        let mine = {
            let (o, names) = (self.open.clone(), names.to_vec());
            move || o.with(|o| o.as_ref().is_some_and(|(open, _)| names.contains(open)))
        };
        ui.bind_class(doc, fly, "open", mine.clone());
        // Shut (hidden) once it has slid back; out again at once.
        let shut = ui.var(true);
        let s = shut.clone();
        ui.bind_class(doc, fly, "shut", move || s.get());
        // Its size across.
        let (l, mut buf) = (self.layout.clone(), String::new());
        ui.effect(doc, move |doc| {
            let Some(size) = l.with(|l| l.collapsed().get(k).map(|c| c.size)) else {
                return;
            };
            buf.clear();
            _ = write!(buf, "{}: {size}px", if side.upright() { "width" } else { "height" });
            doc.set_attr(fly, "style", Some(&buf));
        });
        // The bar: the shown panel's name, dragged to take it out, and the pin that docks the stack back.
        let bar = ui.component(doc, fly, &c::DOCK_FLYOUT_BAR);
        let (l, names_now) = (self.layout.clone(), names.to_vec());
        let title = bar.label;
        ui.effect(doc, move |doc| {
            let shown = l.with(|l| shown_in(l, k));
            if let (Some(t), Some(i)) = (title, shown) {
                doc.set_text(t, shown_part(&names_now[i]));
            }
        });
        let pin = ui.component(doc, bar.node, &c::DOCK_PIN).node;
        doc.set_attr(pin, "title", Some("Dock"));
        let (l, o, names_now) = (self.layout.clone(), self.open.clone(), names.to_vec());
        ui.on_click(pin, move |_| {
            if let Some(name) = names_now.first() {
                let mut now = l.peek();
                if now.pin(name) {
                    o.set(None);
                    l.set(now);
                }
            }
        });
        let names_now = names.to_vec();
        self.drag_tab(
            ui,
            bar.node,
            Rc::new(move |l| shown_in(l, k).map(|i| (first + i, names_now[i].clone()))),
        );
        for (i, name) in names.iter().enumerate() {
            let body = self.body(ui, doc, name);
            _ = doc.move_node(body, fly, None);
            let l = self.layout.clone();
            ui.bind_class(doc, body, "off", move || l.with(|l| shown_in(l, k)) != Some(i));
        }
        // Its inner edge sizes it.
        let edge = match side {
            Side::Left => Edge::Right,
            Side::Right => Edge::Left,
            Side::Top => Edge::Bottom,
            Side::Bottom => Edge::Top,
        };
        let handle = ui.component(doc, fly, &c::RESIZE_EDGE).node;
        doc.set_class(handle, edge.class(), true);
        let (l, dock) = (self.layout.clone(), self.dock);
        drag_float(ui, handle, move |doc, grab, at| match (grab, at) {
            (None, _) => l.with(|l| l.collapsed().get(k).map(|c| Rect::new(0.0, 0.0, c.size, c.size))),
            (Some((from, was)), Some(at)) => {
                let most = doc
                    .element_rect(dock)
                    .map_or(f32::INFINITY, |r| if side.upright() { r.w } else { r.h } - 48.0);
                let by = match side {
                    Side::Left => at.0 - from.0,
                    Side::Right => from.0 - at.0,
                    Side::Top => at.1 - from.1,
                    Side::Bottom => from.1 - at.1,
                };
                let size = (was.w + by).round().min(most).max(FLYOUT_MIN);
                l.update(|l| {
                    if let Some(c) = l.collapsed_mut().get_mut(k) {
                        c.size = size;
                    }
                });
                None
            }
            (Some(_), None) => None,
        });
        self.escape_closes(ui, fly, tabs.first().copied());
        // The pointer resting on a tab slides its panel out; away from it all a while, or a press elsewhere, it
        // slides back, unless it was opened to stay. Gone a while, it's shut.
        let (o, l, names_now, tabs) = (self.open.clone(), self.layout.clone(), names.to_vec(), tabs.to_vec());
        let shared = ui.shared.clone();
        let (rested, away, gone) = (Cell::new(0u32), Cell::new(0u32), Cell::new(0u32));
        ui.tick(move |doc| {
            let hovered = |n: NodeId| doc.tree().get(n).is_some_and(|n| n.state.contains(ElementState::HOVER));
            let open = mine();
            // The pointer resting on one of its tabs.
            match tabs.iter().position(|&t| hovered(t)) {
                Some(i) => {
                    rested.set(rested.get().saturating_add(1));
                    let showing = o.with(|o| o.as_ref().is_some_and(|(n, _)| *n == names_now[i]));
                    if rested.get() >= FLYOUT_HOVER_FRAMES && !showing {
                        show_hidden(&l, &names_now[i]);
                        let stays = open && o.with(|o| o.as_ref().is_some_and(|o| o.1));
                        o.set(Some((names_now[i].clone(), stays)));
                    }
                }
                None => rested.set(0),
            }
            if mine() {
                if shut.peek() {
                    shut.set(false);
                }
                gone.set(0);
                let pressed = shared.pressed.borrow();
                let inside = |n: NodeId| contains(doc, fly, n) || contains(doc, strip, n);
                if pressed.iter().any(|&n| !inside(n)) {
                    o.set(None);
                } else if pressed.iter().any(|&n| contains(doc, fly, n)) {
                    // Pressed in, it stays.
                    o.update(|o| {
                        if let Some(o) = o {
                            o.1 = true;
                        }
                    });
                }
                let near = hovered(fly) || tabs.iter().any(|&t| hovered(t));
                away.set(if near { 0 } else { away.get().saturating_add(1) });
                if away.get() >= FLYOUT_LEAVE_FRAMES && !o.with(|o| o.as_ref().is_some_and(|o| o.1)) {
                    o.set(None);
                }
            } else {
                away.set(0);
                gone.set(gone.get().saturating_add(1));
                if gone.get() >= FLYOUT_SLIDE_FRAMES && !shut.peek() {
                    shut.set(true);
                }
            }
        });
    }

    /// Escape with the focus in `node` slides the flyout out back, and focuses `back` (its first tab).
    fn escape_closes(&self, ui: &mut Ui, node: NodeId, back: Option<NodeId>) {
        let (o, shared) = (self.open.clone(), ui.shared.clone());
        ui.on(node, move |_, e| match e.kind {
            EventKind::Key { key: Key::Escape, .. } if o.with(Option::is_some) => {
                o.set(None);
                if let Some(b) = back {
                    shared.focus_next(e.user, b, sprig_document::FocusFrom::Keyboard, false);
                }
                Reply::Handled
            }
            _ => Reply::Unhandled,
        });
    }
}

/// Which of hidden stack `k`'s panels it shows.
fn shown_in(l: &DockLayout, k: usize) -> Option<usize> {
    match &l.collapsed().get(k)?.dock {
        Dock::Stack { current, .. } => Some(*current),
        Dock::Split { .. } => None,
    }
}

/// Makes hidden panel `name` the one its stack shows.
fn show_hidden(l: &sprig_bind::Var<DockLayout>, name: &str) {
    let shown = l.with(|l| {
        matches!(l.stack_holding(name), Some(Dock::Stack { panels, current, .. })
            if panels.get(*current).is_some_and(|p| p == name))
    });
    if !shown {
        l.update(|l| _ = l.select(name));
    }
}
