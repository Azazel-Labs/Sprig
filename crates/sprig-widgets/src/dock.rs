//! Docked panels: [`Ui::dock`] draws a [`DockLayout`] held in a [`Var`], and changes it as the user drags tabs and
//! splitters. Each panel's content is built once and moves with its panel.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

use sprig_bind::Var;
use sprig_components::dock::{
    Dock, DockDrop, DockLayout, FLOAT_MIN, StackAt, drop_target, float_at, show_drop, show_ghost,
};
use sprig_components::{self as c, DRAG_THRESHOLD, Edge, resize_rect};
use sprig_document::{Document, EventKind, NodeId, Rect};

use crate::basic::set_label;
use crate::{Reply, Ui};

/// Builds a panel's content: given the UI, the page, the panel's body and its name.
type BuildPanel = dyn FnMut(&mut Ui, &mut Document, NodeId, &str);

/// What a dock keeps while it lasts: each panel's body (built the first time it's docked, kept while it's closed),
/// and what builds them.
struct Shelf {
    /// The hidden element bodies wait in while their panel isn't docked.
    node: NodeId,
    /// The scope the dock was built in: the bodies' scopes go with it.
    scope: u32,
    bodies: HashMap<String, NodeId>,
    build: Box<BuildPanel>,
}

/// A tab being dragged: where its press went down, where the pointer is, and whether it has moved far enough to
/// be a drag.
#[derive(Clone, Copy, Default)]
struct Grab {
    from: (f32, f32),
    at: (f32, f32),
    moved: bool,
}

impl Ui {
    /// Panels docked as `layout` says, filling the room they're given: stacks of tabs in splits, and floating
    /// windows over them. `panel` builds a panel's content into its body the first time it's docked, given its
    /// name (a label: `"Scene##2"` shows "Scene"); the content moves with the panel and is kept while it's closed.
    /// A tab's click shows its panel; dragged onto another stack, it joins it (let go over its middle or between
    /// its tabs) or splits it (over an edge), with a hint of where while it's dragged; let go over its own panel's
    /// middle, or off the dock, it floats in a window of its own, moved by the bar on its top and sized by any of
    /// its edges and corners. Dragging a splitter shares the room out. `layout` follows every change, for the app
    /// to keep and save ([`DockLayout`]'s text), and the dock follows `layout`.
    #[track_caller]
    pub fn dock(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        layout: &Var<DockLayout>,
        panel: impl FnMut(&mut Ui, &mut Document, NodeId, &str) + 'static,
    ) -> NodeId {
        let dock = self.component(doc, parent, &c::DOCK).node;
        let shelf_node = self.element(doc, dock, r#"<div class="sp-dock-shelf"></div>"#);
        let shelf = Rc::new(RefCell::new(Shelf {
            node: shelf_node,
            scope: self.place().scope,
            bodies: HashMap::new(),
            build: Box::new(panel),
        }));
        // The frame is built again when the layout's shape changes: not for a splitter's drag or a tab's click.
        let shape = self.var(vec![shape_of(&layout.peek())]);
        let (l, s) = (layout.clone(), shape.clone());
        self.effect(doc, move |_| {
            let now = l.with(shape_of);
            if s.peek()[0] != now {
                s.set(vec![now]);
            }
        });
        let ghost = self.component(doc, dock, &c::DOCK_GHOST);
        let l = layout.clone();
        let site = std::panic::Location::caller();
        self.each(doc, dock, &shape, String::clone, move |ui, doc, dock, _| {
            ui.parts_at(site, |ui| frame(ui, doc, dock, &l, &shelf, ghost))
        });
        // The ghost goes last, over the frame.
        _ = doc.move_node(ghost.node, dock, None);
        dock
    }
}

/// Builds a dock's frame: its splits, stacks and floating windows, as `l` lays them out.
fn frame(
    ui: &mut Ui,
    doc: &mut Document,
    dock: NodeId,
    l: &Var<DockLayout>,
    shelf: &Rc<RefCell<Shelf>>,
    ghost: c::Made,
) {
    let stacks = Rc::new(RefCell::new(Vec::new()));
    let at = Frame {
        layout: l.clone(),
        shelf: shelf.clone(),
        stacks: stacks.clone(),
        dock,
        ghost,
        count: Cell::new(0),
    };
    // Bodies wait on the shelf, and the docked ones are taken from it into their stacks.
    let sh = shelf.borrow();
    for &b in sh.bodies.values() {
        _ = doc.move_node(b, sh.node, None);
    }
    drop(sh);
    let now = l.peek();
    at.part(ui, doc, dock, now.root(), &mut Place::default());
    for (i, f) in now.floating().iter().enumerate() {
        at.float(ui, doc, i, &f.dock);
    }
}

/// The layout without its splits' fractions and stacks' shown tabs: what the frame is built from.
fn shape_of(layout: &DockLayout) -> String {
    fn write(d: &Dock, out: &mut String) {
        match d {
            Dock::Stack { panels, .. } => {
                out.push('[');
                for p in panels {
                    out.push_str(p);
                    out.push('\u{1f}');
                }
                out.push(']');
            }
            Dock::Split {
                vertical,
                first,
                second,
                ..
            } => {
                out.push(if *vertical { 'v' } else { 'h' });
                write(first, out);
                write(second, out);
            }
        }
    }
    let mut out = String::new();
    write(layout.root(), &mut out);
    for f in layout.floating() {
        out.push(';');
        write(&f.dock, &mut out);
    }
    out
}

/// Where a part of a layout is: in the dock or floating window `float`, down `path` (false: a split's first
/// part, true: its second).
#[derive(Clone, Default)]
struct Place {
    float: Option<usize>,
    path: Vec<bool>,
}

impl Place {
    fn get<'a>(&self, l: &'a DockLayout) -> Option<&'a Dock> {
        let d = match self.float {
            None => l.root(),
            Some(i) => &l.floating().get(i)?.dock,
        };
        at_path_ref(d, &self.path)
    }

    fn get_mut<'a>(&self, l: &'a mut DockLayout) -> Option<&'a mut Dock> {
        let d = match self.float {
            None => l.root_mut(),
            Some(i) => &mut l.floating_mut().get_mut(i)?.dock,
        };
        at_path(d, &self.path)
    }
}

/// The part of `d` at `path`.
fn at_path<'a>(mut d: &'a mut Dock, path: &[bool]) -> Option<&'a mut Dock> {
    for &second in path {
        let Dock::Split { first, second: s, .. } = d else {
            return None;
        };
        d = if second { s } else { first };
    }
    Some(d)
}

/// One build of a dock's frame, for one shape of its layout.
struct Frame {
    layout: Var<DockLayout>,
    shelf: Rc<RefCell<Shelf>>,
    stacks: Rc<RefCell<Vec<StackAt>>>,
    dock: NodeId,
    ghost: c::Made,
    count: Cell<usize>,
}

impl Frame {
    /// Floating window `i`, holding `d`: placed and sized as the layout says, moved by its bar and sized by its
    /// edges and corners. Let go, its bar puts it on top.
    #[track_caller]
    fn float(&self, ui: &mut Ui, doc: &mut Document, i: usize, d: &Dock) {
        let w = ui.component(doc, self.dock, &c::DOCK_FLOAT).node;
        let bar = ui.component(doc, w, &c::DOCK_FLOAT_BAR).node;
        let (l, mut buf) = (self.layout.clone(), String::new());
        ui.effect(doc, move |doc| {
            let Some((x, y, fw, fh)) = l.with(|l| l.floating().get(i).map(|f| (f.x, f.y, f.w, f.h))) else {
                return;
            };
            buf.clear();
            _ = write!(buf, "left: {x}px; top: {y}px; width: {fw}px; height: {fh}px");
            doc.set_attr(w, "style", Some(&buf));
        });
        let held = ui.var(false);
        let h = held.clone();
        ui.bind_class(doc, bar, "held", move || h.get());
        let (l, dock) = (self.layout.clone(), self.dock);
        drag_float(ui, bar, move |doc, grab, at| {
            match (grab, at) {
                // Pressed: where it is now.
                (None, _) => {
                    held.set(true);
                    l.with(|l| l.floating().get(i).map(|f| Rect::new(f.x, f.y, f.w, f.h)))
                }
                (Some((from, pos)), Some(at)) => {
                    let (x, y) = (pos.x + at.0 - from.0, pos.y + at.1 - from.1);
                    let area = doc.element_rect(dock).map(|r| (r.w, r.h));
                    l.update(|l| {
                        if let Some(f) = l.floating_mut().get_mut(i) {
                            (f.x, f.y) = area.map_or((x, y), |(aw, ah)| float_at(aw, ah, x, y, f.w));
                        }
                    });
                    None
                }
                // Let go: on top.
                (Some(_), None) => {
                    held.set(false);
                    if l.with(|l| i + 1 < l.floating().len()) {
                        l.update(|l| _ = l.raise(i));
                    }
                    None
                }
            }
        });
        self.part(
            ui,
            doc,
            w,
            d,
            &mut Place {
                float: Some(i),
                path: Vec::new(),
            },
        );
        // Its edges and corners size it, kept in the dock.
        for edge in Edge::ALL {
            let handle = ui.component(doc, w, &c::RESIZE_EDGE).node;
            doc.set_class(handle, edge.class(), true);
            let held = ui.var(false);
            let h = held.clone();
            ui.bind_class(doc, handle, "held", move || h.get());
            let l = self.layout.clone();
            drag_float(ui, handle, move |doc, grab, at| match (grab, at) {
                (None, _) => {
                    held.set(true);
                    l.with(|l| l.floating().get(i).map(|f| Rect::new(f.x, f.y, f.w, f.h)))
                }
                (Some((from, was)), Some(at)) => {
                    let area = doc.element_rect(dock).map(|r| Rect::new(0.0, 0.0, r.w, r.h));
                    let r = resize_rect(was, edge, (at.0 - from.0, at.1 - from.1), FLOAT_MIN, area);
                    l.update(|l| {
                        if let Some(f) = l.floating_mut().get_mut(i) {
                            (f.x, f.y, f.w, f.h) = (r.x, r.y, r.w, r.h);
                        }
                    });
                    None
                }
                (Some(_), None) => {
                    held.set(false);
                    None
                }
            });
        }
    }

    #[track_caller]
    fn part(&self, ui: &mut Ui, doc: &mut Document, parent: NodeId, d: &Dock, path: &mut Place) {
        match d {
            Dock::Split {
                vertical,
                fraction,
                first,
                second,
            } => {
                let f = ui.var(*fraction);
                let (a, b) = ui.split(doc, parent, *vertical, &f);
                // A splitter's drag goes into the layout.
                let (l, at) = (self.layout.clone(), path.clone());
                ui.effect(doc, move |_| {
                    let share = f.get();
                    let same =
                        l.with(|l| matches!(at.get(l), Some(Dock::Split { fraction, .. }) if *fraction == share));
                    if !same {
                        l.update(|l| {
                            if let Some(Dock::Split { fraction, .. }) = at.get_mut(l) {
                                *fraction = share;
                            }
                        });
                    }
                });
                path.path.push(false);
                self.part(ui, doc, a, first, path);
                path.path.pop();
                path.path.push(true);
                self.part(ui, doc, b, second, path);
                path.path.pop();
            }
            Dock::Stack { panels, .. } => self.stack(ui, doc, parent, panels, path),
        }
    }

    #[track_caller]
    fn stack(&self, ui: &mut Ui, doc: &mut Document, parent: NodeId, panels: &[String], path: &Place) {
        let stack = ui.component(doc, parent, &c::DOCK_STACK).node;
        let tabs = ui.component(doc, stack, &c::TABS).node;
        let first = self.count.get();
        self.count.set(first + panels.len());
        for (i, name) in panels.iter().enumerate() {
            let shown = {
                let (l, at) = (self.layout.clone(), path.clone());
                move || l.with(|l| matches!(at.get(l), Some(Dock::Stack { current, .. }) if *current == i))
            };
            let tab = ui.component(doc, tabs, &c::DOCK_TAB);
            set_label(doc, &tab, shown_part(name));
            let s = shown.clone();
            ui.bind_class(doc, tab.node, "on", s);
            let (l, n) = (self.layout.clone(), name.clone());
            ui.on_click(tab.node, move |_| {
                if !l.with(|l| shown_now(l, &n)) {
                    l.update(|l| l.select(&n));
                }
            });
            self.drag_tab(ui, tab.node, first + i, name);
            // The panel's body, built the first time, taken from the shelf.
            let body = self.body(ui, doc, name);
            _ = doc.move_node(body, stack, None);
            ui.bind_class(doc, body, "off", move || !shown());
        }
        let hint = ui.component(doc, stack, &c::DOCK_HINT).node;
        self.stacks.borrow_mut().push(StackAt {
            node: stack,
            tabs,
            hint,
            first,
            len: panels.len(),
        });
    }

    /// Panel `name`'s body: built into the shelf the first time it's asked for, in a scope of the dock's.
    #[track_caller]
    fn body(&self, ui: &mut Ui, doc: &mut Document, name: &str) -> NodeId {
        if let Some(&b) = self.shelf.borrow().bodies.get(name) {
            return b;
        }
        let (node, owner) = {
            let sh = self.shelf.borrow();
            (sh.node, sh.scope)
        };
        let mut body = None;
        let shelf = self.shelf.clone();
        let scope = ui.build_in(doc, node, None, |ui, doc| {
            let b = ui.component(doc, node, &c::DOCK_BODY).node;
            body = Some(b);
            // Built with the shelf let go, so a panel can build a dock of its own.
            let mut build = std::mem::replace(&mut shelf.borrow_mut().build, Box::new(|_, _, _, _| {}));
            ui.app_code(|ui| build(ui, doc, b, name));
            shelf.borrow_mut().build = build;
        });
        ui.adopt(owner, scope);
        let b = body.expect("the body was just built");
        self.shelf.borrow_mut().bodies.insert(name.to_owned(), b);
        b
    }

    /// Lets tab `tab`, panel number `n`, be dragged to another stack: the hint shows where it would go, its ghost
    /// follows the pointer, and the layout changes when it's let go.
    fn drag_tab(&self, ui: &mut Ui, tab: NodeId, n: usize, name: &str) {
        let grab: Rc<Cell<Option<Grab>>> = Rc::default();
        let (l, stacks, dock) = (self.layout.clone(), self.stacks.clone(), self.dock);
        let (ghost, ghost_made) = (self.ghost.node, self.ghost);
        let name = name.to_owned();
        ui.on(tab, move |doc, e| {
            match e.kind {
                EventKind::Press { x, y } => {
                    grab.set(Some(Grab {
                        from: (x, y),
                        at: (x, y),
                        moved: false,
                    }));
                    Reply::Unhandled
                }
                EventKind::Drag { x, y } => {
                    let Some(mut g) = grab.get() else {
                        return Reply::Unhandled;
                    };
                    g.at = (x, y);
                    if !g.moved && (x - g.from.0).hypot(y - g.from.1) > DRAG_THRESHOLD {
                        g.moved = true;
                        set_label(doc, &ghost_made, shown_part(&name));
                        doc.set_class(tab, "dragging", true);
                    }
                    grab.set(Some(g));
                    if g.moved {
                        let stacks = stacks.borrow();
                        let target = drop_target(doc, dock, &stacks, n, g.at);
                        show_ghost(
                            doc,
                            dock,
                            ghost,
                            Some(g.at),
                            matches!(target, Some(DockDrop::Float { .. })),
                        );
                        show_drop(doc, &stacks, target);
                    }
                    Reply::Handled
                }
                EventKind::Release => {
                    let Some(g) = grab.take() else {
                        return Reply::Unhandled;
                    };
                    if !g.moved {
                        return Reply::Unhandled;
                    }
                    let stacks = stacks.borrow().clone();
                    show_ghost(doc, dock, ghost, None, false);
                    show_drop(doc, &stacks, None);
                    doc.set_class(tab, "dragging", false);
                    if let Some(target) = drop_target(doc, dock, &stacks, n, g.at) {
                        // Taken out of the layout to change, so no binding reads it while it changes.
                        let mut now = l.peek();
                        if now.drop_at(&stacks, n, target) {
                            l.set(now);
                        }
                    }
                    Reply::Handled
                }
                _ => Reply::Unhandled,
            }
        });
    }
}

/// A floating window's drag: where the press went down, and where the window was then.
type Held = ((f32, f32), Rect);

/// Lets `node` be dragged: `step` is given the page, where the press went down and what it held then (`None` on
/// the press itself, when `step` returns what to hold), and where the pointer is (`None` when it's let go).
fn drag_float(
    ui: &mut Ui,
    node: NodeId,
    mut step: impl FnMut(&mut Document, Option<Held>, Option<(f32, f32)>) -> Option<Rect> + 'static,
) {
    let grab: Rc<Cell<Option<Held>>> = Rc::default();
    ui.on(node, move |doc, e| match e.kind {
        EventKind::Press { x, y } => {
            grab.set(step(doc, None, None).map(|held| ((x, y), held)));
            Reply::Handled
        }
        EventKind::Drag { x, y } => match grab.get() {
            Some(g) => {
                step(doc, Some(g), Some((x, y)));
                Reply::Handled
            }
            None => Reply::Unhandled,
        },
        EventKind::Release => match grab.take() {
            Some(g) => {
                step(doc, Some(g), None);
                Reply::Handled
            }
            None => Reply::Unhandled,
        },
        _ => Reply::Unhandled,
    });
}

/// [`at_path`] on a part of a layout that isn't being changed.
fn at_path_ref<'a>(mut d: &'a Dock, path: &[bool]) -> Option<&'a Dock> {
    for &second in path {
        let Dock::Split { first, second: s, .. } = d else {
            return None;
        };
        d = if second { s } else { first };
    }
    Some(d)
}

/// Whether panel `name` is the one its stack shows.
fn shown_now(layout: &DockLayout, name: &str) -> bool {
    fn find(d: &Dock, name: &str) -> Option<bool> {
        match d {
            Dock::Stack { panels, current } => panels.iter().position(|p| p == name).map(|i| i == *current),
            Dock::Split { first, second, .. } => find(first, name).or_else(|| find(second, name)),
        }
    }
    find(layout.root(), name).unwrap_or(false)
}

/// What a label shows: the part before `##`.
fn shown_part(label: &str) -> &str {
    label.split_once("##").map_or(label, |(shown, _)| shown)
}
