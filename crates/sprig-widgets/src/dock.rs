//! Docked panels: [`Ui::dock`] draws a [`DockLayout`] held in a [`Var`], and changes it as the user drags tabs and
//! splitters. Each panel's content is built once and moves with its panel.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

use sprig_bind::Var;
use sprig_components::dock::{
    CloseScope, Dock, DockDrop, DockLayout, FLOAT_MIN, Side, StackAt, TabAction, drop_target, float_at, float_rect,
    show_drop, show_ghost,
};
use sprig_components::{self as c, DRAG_THRESHOLD, Edge, resize_rect};
use sprig_document::{Document, EventKind, NodeId, Rect};

use crate::basic::set_label;
use crate::{Reply, Ui};

/// Builds a panel's content: given the UI, the page, the panel's body and its name.
type BuildPanel = dyn FnMut(&mut Ui, &mut Document, NodeId, &str);

/// Builds the app's own items of a tab's menu: given the UI, the page, the menu's popup and the tab's panel.
type BuildTabMenu = dyn FnMut(&mut Ui, &mut Document, NodeId, &str);

/// Asks the app whether a panel the user is closing may close: given the page and the panel.
type MayClose = dyn FnMut(&mut Document, &str) -> bool;

/// What an app adds to a dock's behavior ([`Ui::dock_with`]): items of its own in tabs' menus, and a say in which
/// panels close.
#[derive(Default)]
pub struct DockHooks {
    tab_menu: Option<Box<BuildTabMenu>>,
    may_close: Option<Box<MayClose>>,
}

impl DockHooks {
    /// No hooks: what [`Ui::dock`] uses.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds items of the app's own at the end of each tab's menu (after the built-in ones), given the UI, the
    /// page, the menu's popup to build them in ([`Ui::menu_item`]...) and the tab's panel: one panel's, or every
    /// tab's.
    pub fn tab_menu(mut self, build: impl FnMut(&mut Ui, &mut Document, NodeId, &str) + 'static) -> Self {
        self.tab_menu = Some(Box::new(build));
        self
    }

    /// Asks `may_close` before the user's close (a tab's close button or menu) closes a panel: false keeps it, to
    /// confirm unsaved work first. The app closes it later with [`DockLayout::close`] if it likes.
    pub fn may_close(mut self, may_close: impl FnMut(&mut Document, &str) -> bool + 'static) -> Self {
        self.may_close = Some(Box::new(may_close));
        self
    }
}

/// What a dock keeps while it lasts: each panel's body (built the first time it's docked, kept while it's closed),
/// and what builds them.
pub(crate) struct Shelf {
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
    /// Panels docked as `layout` says, filling the room they're given: stacks of tabs in splits, floating windows
    /// over them, and stacks hidden to tabs along the dock's sides. `panel` builds a panel's content into its body
    /// the first time it's docked, given its name (a label: `"Scene##2"` shows "Scene"); the content moves with the
    /// panel and is kept while it's closed. A tab's click shows its panel; dragged onto another stack, it joins it
    /// (let go over its middle or between its tabs) or splits it (over an edge), with a hint of where while it's
    /// dragged; let go over its own panel's middle, or off the dock, it floats in a window of its own, moved by the
    /// bar on its top and sized by any of its edges and corners. Dragging a splitter shares the room out. A stack
    /// whose panels may [auto-hide](sprig_components::dock::PanelOptions::auto_hide) has a pin that hides it to
    /// the nearest side, where a tab's click (or the pointer resting on it) slides it out. A tab's right click
    /// opens its menu: close, float or dock, auto-hide or pin, as its options allow. `layout` follows every
    /// change, for the app to keep and save ([`DockLayout`]'s text), and the dock follows `layout`; what the user
    /// may do is its options' and lock's to say.
    #[track_caller]
    pub fn dock(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        layout: &Var<DockLayout>,
        panel: impl FnMut(&mut Ui, &mut Document, NodeId, &str) + 'static,
    ) -> NodeId {
        self.dock_with(doc, parent, layout, DockHooks::new(), panel)
    }

    /// [`Ui::dock`], with the app's `hooks`: items of its own in tabs' menus, and a say in what closes.
    #[track_caller]
    pub fn dock_with(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        layout: &Var<DockLayout>,
        hooks: DockHooks,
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
        let hooks = Rc::new(RefCell::new(hooks));
        // Which hidden panel is slid out, kept as the frame is built again.
        let open: Var<Option<(String, bool)>> = self.var(None);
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
            ui.parts_at(site, |ui| frame(ui, doc, dock, &l, &shelf, &hooks, &open, ghost))
        });
        // The ghost goes last, over the frame.
        _ = doc.move_node(ghost.node, dock, None);
        dock
    }
}

/// Builds a dock's frame: its splits, stacks, floating windows and hidden stacks, as `l` lays them out.
#[allow(clippy::too_many_arguments)]
fn frame(
    ui: &mut Ui,
    doc: &mut Document,
    dock: NodeId,
    l: &Var<DockLayout>,
    shelf: &Rc<RefCell<Shelf>>,
    hooks: &Rc<RefCell<DockHooks>>,
    open: &Var<Option<(String, bool)>>,
    ghost: c::Made,
) {
    let stacks = Rc::new(RefCell::new(Vec::new()));
    let at = Frame {
        layout: l.clone(),
        shelf: shelf.clone(),
        hooks: hooks.clone(),
        open: open.clone(),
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
    at.sides(ui, doc, &now);
}

/// The layout without its splits' fractions and stacks' shown tabs, with what its options allow: what the frame
/// is built from.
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
    for c in layout.collapsed() {
        out.push_str(c.side.class());
        write(&c.dock, &mut out);
    }
    _ = write!(
        out,
        "{}{}{:?}",
        layout.locked(),
        layout.tab_menu(),
        layout.hidden_tab_actions()
    );
    for p in layout.panels() {
        _ = write!(out, "{:?}", layout.options(p));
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

/// Which panel a drag handle drags when its drag starts, by number and name, if any.
pub(crate) type Which = Rc<dyn Fn(&DockLayout) -> Option<(usize, String)>>;

/// One build of a dock's frame, for one shape of its layout.
pub(crate) struct Frame {
    pub(crate) layout: Var<DockLayout>,
    pub(crate) shelf: Rc<RefCell<Shelf>>,
    hooks: Rc<RefCell<DockHooks>>,
    /// The hidden panel slid out, and whether it stays out when the pointer leaves (opened by a click or a key,
    /// or pressed in).
    pub(crate) open: Var<Option<(String, bool)>>,
    stacks: Rc<RefCell<Vec<StackAt>>>,
    pub(crate) dock: NodeId,
    ghost: c::Made,
    pub(crate) count: Cell<usize>,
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
                // A splitter's drag goes into the layout: only the drag, not the layout changing under it (the
                // frame is built again when its shape does).
                let (l, at, last) = (self.layout.clone(), path.clone(), Cell::new(*fraction));
                ui.effect(doc, move |_| {
                    let share = f.get();
                    if share != last.get() {
                        last.set(share);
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
            let (n, name_now) = (first + i, name.clone());
            self.drag_tab(ui, tab.node, Rc::new(move |_| Some((n, name_now.clone()))));
            self.tab_extras(ui, doc, tab.node, stack, name);
            // The panel's body, built the first time, taken from the shelf.
            let body = self.body(ui, doc, name);
            _ = doc.move_node(body, stack, None);
            ui.bind_class(doc, body, "off", move || !shown());
        }
        // A stack whose panels may all hide has a pin that hides it to the nearest side.
        if let Some(name) = panels.first().filter(|p| self.layout.with(|l| l.may_hide(p))) {
            doc.set_class(stack, "pinnable", true);
            let pin = ui.component(doc, stack, &c::DOCK_PIN).node;
            doc.set_class(pin, "on", true);
            let (l, dock, name) = (self.layout.clone(), self.dock, name.clone());
            ui.on_click(pin, move |doc| unpin(doc, &l, dock, stack, &name));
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

    /// A tab's close button, if its panel closes, and its menu, if tabs have menus. `stack` is the element its
    /// stack is drawn as (where a float from its menu starts).
    #[track_caller]
    pub(crate) fn tab_extras(&self, ui: &mut Ui, doc: &mut Document, tab: NodeId, stack: NodeId, name: &str) {
        let (closable, menu) = self
            .layout
            .with(|l| (l.options(name).closable && !l.locked(), l.tab_menu()));
        if closable {
            let close = ui.component(doc, tab, &c::DOCK_CLOSE).node;
            let (l, hooks, name) = (self.layout.clone(), self.hooks.clone(), name.to_owned());
            ui.on(close, move |doc, e| match e.kind {
                EventKind::Press { .. } => {
                    close_panels(doc, &l, &hooks, &name, CloseScope::This);
                    Reply::Handled
                }
                _ => Reply::Unhandled,
            });
        }
        if !menu {
            return;
        }
        let popup = ui.context_menu(doc, stack, tab);
        let actions = self.layout.with(|l| l.tab_actions(name));
        for (k, &(action, label, can)) in actions.iter().enumerate() {
            if k > 0 && matches!(actions[k - 1].0, TabAction::Close(_)) != matches!(action, TabAction::Close(_)) {
                ui.separator(doc, popup);
            }
            let (l, hooks, name, dock) = (self.layout.clone(), self.hooks.clone(), name.to_owned(), self.dock);
            let item = ui.menu_item(doc, popup, label, "", move |doc| match action {
                TabAction::Close(scope) => close_panels(doc, &l, &hooks, &name, scope),
                TabAction::Float => {
                    let mut now = l.peek();
                    let done = if now.is_floating(&name) {
                        now.dock_back(&name)
                    } else {
                        float_rect(doc, dock, stack).is_some_and(|(x, y, w, h)| now.float(&name, x, y, w, h))
                    };
                    if done {
                        l.set(now);
                    }
                }
                TabAction::AutoHide => {
                    if l.with(|l| l.collapsed_holding(&name).is_some()) {
                        l.update(|l| _ = l.pin(&name));
                    } else {
                        unpin(doc, &l, dock, stack, &name);
                    }
                }
            });
            if !can {
                doc.set_attr(item, "disabled", Some(""));
            }
        }
        let mut hooks = self.hooks.borrow_mut();
        if let Some(build) = hooks.tab_menu.as_mut() {
            ui.app_code(|ui| build(ui, doc, popup, name));
        }
    }

    /// Panel `name`'s body: built into the shelf the first time it's asked for, in a scope of the dock's.
    #[track_caller]
    pub(crate) fn body(&self, ui: &mut Ui, doc: &mut Document, name: &str) -> NodeId {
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

    /// Lets `handle` (a tab, or a flyout's bar) drag a panel to another stack: `which` says its number and name
    /// when the drag starts. The hint shows where it would go, its ghost follows the pointer, and the layout
    /// changes when it's let go. A panel that can't move or reorder, or any in a locked layout, doesn't drag.
    pub(crate) fn drag_tab(&self, ui: &mut Ui, handle: NodeId, which: Which) {
        let grab: Rc<Cell<Option<Grab>>> = Rc::default();
        let dragged: Rc<Cell<usize>> = Rc::default();
        let (l, stacks, dock) = (self.layout.clone(), self.stacks.clone(), self.dock);
        let (ghost, ghost_made) = (self.ghost.node, self.ghost);
        ui.on(handle, move |doc, e| {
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
                        let Some((n, name)) = l.with(|l| {
                            which(l).filter(|(_, name)| {
                                let o = l.options(name);
                                !l.locked() && (o.movable || o.reorderable)
                            })
                        }) else {
                            grab.set(None);
                            return Reply::Unhandled;
                        };
                        g.moved = true;
                        dragged.set(n);
                        set_label(doc, &ghost_made, shown_part(&name));
                        doc.set_class(handle, "dragging", true);
                    }
                    grab.set(Some(g));
                    if g.moved {
                        let stacks = stacks.borrow();
                        let target = l.with(|l| drop_target(doc, dock, l, &stacks, dragged.get(), g.at));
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
                    doc.set_class(handle, "dragging", false);
                    let n = dragged.get();
                    if let Some(target) = l.with(|l| drop_target(doc, dock, l, &stacks, n, g.at)) {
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

/// Closes `name`'s `scope` as the user asked, each panel the app's [`DockHooks::may_close`] lets go.
fn close_panels(
    doc: &mut Document,
    l: &Var<DockLayout>,
    hooks: &Rc<RefCell<DockHooks>>,
    name: &str,
    scope: CloseScope,
) {
    let mut now = l.peek();
    let mut hooks = hooks.borrow_mut();
    let closed = now.close_with(name, scope, |p| hooks.may_close.as_mut().is_none_or(|ask| ask(doc, p)));
    if !closed.is_empty() {
        l.set(now);
    }
}

/// Hides the stack drawn as `stack` (holding `name`) to the side of dock element `dock` it's nearest, its flyout
/// as wide (or high) as it is.
pub(crate) fn unpin(doc: &Document, l: &Var<DockLayout>, dock: NodeId, stack: NodeId, name: &str) {
    let (Some(r), Some(area)) = (doc.element_rect(stack), doc.element_rect(dock)) else {
        return;
    };
    let side = Side::nearest(r, area);
    let size = if side.upright() { r.w } else { r.h };
    let mut now = l.peek();
    if now.unpin(name, side, size) {
        l.set(now);
    }
}

/// A floating window's drag: where the press went down, and where the window was then.
pub(crate) type Held = ((f32, f32), Rect);

/// Lets `node` be dragged: `step` is given the page, where the press went down and what it held then (`None` on
/// the press itself, when `step` returns what to hold), and where the pointer is (`None` when it's let go).
pub(crate) fn drag_float(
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
            Dock::Stack { panels, current, .. } => panels.iter().position(|p| p == name).map(|i| i == *current),
            Dock::Split { first, second, .. } => find(first, name).or_else(|| find(second, name)),
        }
    }
    find(layout.root(), name).unwrap_or(false)
}

/// What a label shows: the part before `##`.
pub(crate) fn shown_part(label: &str) -> &str {
    label.split_once("##").map_or(label, |(shown, _)| shown)
}
