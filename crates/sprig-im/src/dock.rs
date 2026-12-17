//! Docked panels: [`Ui::dock`] draws a [`DockLayout`] and changes it as the user drags tabs and splitters.

use std::fmt::Write;

use sprig_components::dock::{
    CloseScope, Dock, DockDrop, DockLayout, FLOAT_MIN, Floating, Side, StackAt, TabAction, drop_target, float_at,
    float_rect, show_drop, show_ghost,
};
use sprig_components::{DRAG_THRESHOLD, Edge, resize_rect};
use sprig_document::{Document, NodeId, Rect};

use crate::{Kind, Response, Ui, hash_str, mix, shown_part};

/// What an app's dock builds and decides ([`Ui::dock_with`]): each panel's content, items of its own in tabs'
/// menus, and whether a panel the user is closing may close. [`Ui::dock`] takes a closure for the first alone.
pub trait DockApp<'d> {
    /// Builds panel `name`'s content (a label: `"Scene##2"` shows "Scene").
    fn panel(&mut self, ui: &mut Ui<'d>, name: &str);

    /// Builds items of the app's own at the end of panel `name`'s tab menu, after the built-in ones, while it's
    /// open: [`Ui::menu_item`]s and the like. None by default.
    fn tab_menu(&mut self, ui: &mut Ui<'d>, name: &str) {
        _ = (ui, name);
    }

    /// Whether panel `name`, which the user is closing (its tab's close button or menu), may close: false keeps
    /// it, to confirm unsaved work first. True by default.
    fn may_close(&mut self, name: &str) -> bool {
        _ = name;
        true
    }
}

/// [`Ui::dock`]'s closure, as a [`DockApp`].
struct Panels<F>(F);

impl<'d, F: FnMut(&mut Ui<'d>, &str)> DockApp<'d> for Panels<F> {
    fn panel(&mut self, ui: &mut Ui<'d>, name: &str) {
        (self.0)(ui, name);
    }
}

/// The tab being dragged: its panel's number, where the pointer is, and whether it was let go this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Dragging {
    pub(crate) panel: usize,
    pub(crate) at: (f32, f32),
    pub(crate) dropped: bool,
}

/// Where a split is in a layout: in the dock or floating window `float`, down the first `depth` bits of `bits`
/// (each set bit a split's second part).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Path {
    float: Option<usize>,
    bits: u64,
    depth: u8,
}

impl Path {
    fn down(self, second: bool) -> Path {
        Path {
            bits: self.bits | (u64::from(second) << self.depth.min(63)),
            depth: self.depth.saturating_add(1),
            ..self
        }
    }

    fn get_mut(self, l: &mut DockLayout) -> Option<&mut Dock> {
        let mut d = match self.float {
            None => l.root_mut(),
            Some(i) => &mut l.floating_mut().get_mut(i)?.dock,
        };
        for k in 0..self.depth.min(64) {
            let Dock::Split { first, second, .. } = d else {
                return None;
            };
            d = if self.bits >> k & 1 == 1 { second } else { first };
        }
        Some(d)
    }
}

/// What the user did this frame, changed in the layout once it's drawn.
pub(crate) enum Change {
    Fraction(Path, f32),
    Select(String),
    Rect(usize, [f32; 4]),
    Size(usize, f32),
    Raise(usize),
    Close(String, CloseScope),
    Float(String, NodeId),
    DockBack(String),
    Unpin(String, NodeId),
    Pin(String),
}

/// What a dock walk carries down: the layout, the panels counted so far, the tab being dragged, what the user
/// changed, and the app.
pub(crate) struct Walk<'f, 'a, 'd> {
    /// The dock's id: a panel's body's is made from it and the panel's name alone, so the panel's widgets keep
    /// their state in whichever stack it's in.
    pub(crate) seed: u64,
    pub(crate) layout: &'f DockLayout,
    pub(crate) dock: NodeId,
    pub(crate) count: usize,
    pub(crate) drag: Option<Dragging>,
    pub(crate) changes: Vec<Change>,
    pub(crate) app: &'a mut dyn DockApp<'d>,
}

impl<'d> Ui<'d> {
    /// Panels docked as `layout` says, filling the room it's given: stacks of tabs in splits, floating windows over
    /// them, and stacks hidden to tabs along the dock's sides. `build` builds the shown panel of each stack, given
    /// its name (a label: `"Scene##2"` shows "Scene"). A tab's click shows its panel; dragged onto another stack, it
    /// joins it as a tab (let go over its middle or tabs) or splits it (over an edge), with a hint of where while
    /// it's dragged; let go over its own panel's middle, or off the dock, it floats in a window of its own, moved by
    /// the bar on its top and sized by any of its edges and corners. Dragging a splitter shares the room out. A
    /// stack whose panels may [auto-hide](sprig_components::dock::PanelOptions::auto_hide) has a pin that hides it
    /// to the nearest side, where a tab's click (or the pointer resting on it) slides it out. A tab's right click
    /// opens its menu: close, float or dock, auto-hide or pin, as its options allow. The changes are made to
    /// `layout`, which the app keeps (and saves, as [`DockLayout`]'s text), and what the user may do is its options'
    /// and lock's to say: the response is `changed` when it changed.
    ///
    /// ```ignore
    /// ui.dock("editor", &mut app.layout, |ui, panel| match panel {
    ///     "Hierarchy" => app.hierarchy(ui),
    ///     "Scene" => app.scene(ui),
    ///     _ => app.log(ui),
    /// });
    /// ```
    #[track_caller]
    pub fn dock(&mut self, id: &str, layout: &mut DockLayout, build: impl FnMut(&mut Self, &str)) -> Response {
        self.parts(|ui| ui.dock_in(id, layout, &mut Panels(build)))
    }

    /// [`Ui::dock`], with an `app` that also adds items to tabs' menus and has a say in what closes.
    #[track_caller]
    pub fn dock_with(&mut self, id: &str, layout: &mut DockLayout, app: &mut impl DockApp<'d>) -> Response {
        self.parts(|ui| ui.dock_in(id, layout, app))
    }

    fn dock_in(&mut self, id: &str, layout: &mut DockLayout, app: &mut dyn DockApp<'d>) -> Response {
        let s = self.widget(Kind::Dock, Some(id));
        let start = self.cx.dock_stacks.len();
        let dock = self.slot(s).node;
        let area = self.doc.element_rect(dock).map(|r| (r.w, r.h));
        let mut walk = Walk {
            seed: self.slot(s).id,
            layout,
            dock,
            count: 0,
            drag: None,
            changes: Vec::new(),
            app,
        };
        let ghost = self.inside(s, |ui| {
            ui.dock_part(walk.layout.root(), Path::default(), &mut walk);
            for (i, f) in walk.layout.floating().iter().enumerate() {
                ui.dock_float(i, f, area, &mut walk);
            }
            ui.dock_sides(s, &mut walk);
            let g = ui.widget(Kind::DockGhost, None);
            if let Some(d) = walk.drag {
                ui.set_label(g, shown_part(walk.layout.panel(d.panel).unwrap_or_default()));
            }
            ui.slot(g).node
        });
        let Walk { drag, changes, app, .. } = walk;
        let mut changed = false;
        for c in changes {
            changed |= apply(self.doc, layout, dock, c, app);
        }

        // The ghost follows the pointer; where the tab would go is hinted on the stack under it, and it's docked
        // there when let go.
        let stacks = &self.cx.dock_stacks[start..];
        let target = drag.and_then(|d| drop_target(self.doc, dock, layout, stacks, d.panel, d.at));
        let floats = matches!(target, Some(DockDrop::Float { .. }));
        show_ghost(self.doc, dock, ghost, drag.filter(|d| !d.dropped).map(|d| d.at), floats);
        show_drop(self.doc, stacks, target.filter(|_| drag.is_some_and(|d| !d.dropped)));
        if let (Some(d), Some(target)) = (drag, target)
            && d.dropped
        {
            changed |= layout.drop_at(stacks, d.panel, target);
        }
        self.cx.dock_stacks.truncate(start);
        self.response(s, false, changed)
    }

    /// Builds one part of a dock: a split of two parts, or a stack.
    fn dock_part(&mut self, d: &Dock, path: Path, walk: &mut Walk<'_, '_, 'd>) {
        match d {
            Dock::Split {
                vertical,
                fraction,
                first,
                second,
            } => {
                let mut share = *fraction;
                self.split("dock", *vertical, &mut share, |ui| {
                    ui.pane(|ui| ui.dock_part(first, path.down(false), walk));
                    ui.pane(|ui| ui.dock_part(second, path.down(true), walk));
                });
                if share != *fraction {
                    walk.changes.push(Change::Fraction(path, share));
                }
            }
            Dock::Stack { panels, current, .. } => {
                let s = self.widget(Kind::DockStack, None);
                let stack = self.slot(s).node;
                let first = walk.count;
                let pinnable = panels.first().is_some_and(|p| walk.layout.may_hide(p));
                let (tabs, hint) = self.inside(s, |ui| {
                    let t = ui.widget(Kind::Tabs, None);
                    // A tab chosen this frame is shown this frame, as the layout it's chosen in draws it.
                    let mut shown = *current;
                    // The tabs' elements, in order: their menus' popups are built among them.
                    let mut nodes = std::mem::take(&mut ui.cx.dock_tabs);
                    nodes.clear();
                    ui.inside(t, |ui| {
                        for (i, panel) in panels.iter().enumerate() {
                            ui.id(panel.as_str());
                            let (tab, clicked) = ui.dock_tab(Kind::DockTab, panel, first + i, stack, walk);
                            if clicked && shown != i {
                                shown = i;
                                walk.changes.push(Change::Select(panel.clone()));
                            }
                            nodes.push(ui.slot(tab).node);
                        }
                    });
                    for (i, &node) in nodes.iter().enumerate() {
                        ui.doc.set_class(node, "on", i == shown);
                    }
                    ui.cx.dock_tabs = nodes;
                    if let Some(panel) = panels.get(shown) {
                        ui.dock_body(panel, walk);
                    }
                    ui.doc.set_class(stack, "pinnable", pinnable);
                    if pinnable {
                        let p = ui.widget(Kind::DockPin, None);
                        let node = ui.slot(p).node;
                        ui.doc.set_class(node, "on", true);
                        if ui.slot(p).input.clicks > 0 {
                            walk.changes.push(Change::Unpin(panels[0].clone(), stack));
                        }
                    }
                    let h = ui.widget(Kind::DockHint, None);
                    (ui.slot(t).node, ui.slot(h).node)
                });
                self.cx.dock_stacks.push(StackAt {
                    node: stack,
                    tabs,
                    hint,
                    first,
                    len: panels.len(),
                });
                walk.count += panels.len();
            }
        }
    }

    /// Panel `panel`'s body, built by the app.
    pub(crate) fn dock_body(&mut self, panel: &str, walk: &mut Walk<'_, '_, 'd>) {
        let id = mix(walk.seed, hash_str(panel));
        let b = self
            .cx
            .place(self.doc, Kind::DockBody, id, std::panic::Location::caller());
        let app = &mut *walk.app;
        self.inside(b, |ui| ui.app_code(|ui| app.panel(ui, panel)));
    }

    /// Floating window `i`, `f`, in a dock `area` wide and high: its bar moves it, its edges and corners size it,
    /// and its bar let go puts it on top.
    fn dock_float(&mut self, i: usize, f: &Floating, area: Option<(f32, f32)>, walk: &mut Walk<'_, '_, 'd>) {
        let w = self.widget(Kind::DockFloat, None);
        let node = self.slot(w).node;
        let mut rect = [f.x, f.y, f.w, f.h];
        let released = self.inside(w, |ui| {
            let bar = ui.widget(Kind::DockFloatBar, None);
            let slot = ui.slot(bar);
            let (bar_node, held, input) = (slot.node, slot.held, slot.input);
            let st = ui.stored(bar);
            if let Some(at) = input.press {
                st.grab = Some((at, (rect[0], rect[1])));
            }
            if let (Some((from, pos)), Some(at)) = (st.grab, input.drag) {
                let (x, y) = (pos.0 + at.0 - from.0, pos.1 + at.1 - from.1);
                (rect[0], rect[1]) = area.map_or((x, y), |(aw, ah)| float_at(aw, ah, x, y, rect[2]));
            }
            if input.released {
                st.grab = None;
            }
            ui.doc.set_class(bar_node, "held", held);
            ui.dock_part(
                &f.dock,
                Path {
                    float: Some(i),
                    ..Path::default()
                },
                walk,
            );
            for edge in Edge::ALL {
                let e = ui.widget(Kind::ResizeEdge, None);
                let slot = ui.slot(e);
                let (edge_node, held, input) = (slot.node, slot.held, slot.input);
                ui.doc.set_class(edge_node, edge.class(), true);
                ui.doc.set_class(edge_node, "held", held);
                let st = ui.stored(e);
                if let Some(at) = input.press {
                    st.grab = Some((at, at));
                    st.rect = rect;
                }
                if let (Some((from, _)), Some(at)) = (st.grab, input.drag) {
                    let [x, y, w, h] = st.rect;
                    let room = area.map(|(aw, ah)| Rect::new(0.0, 0.0, aw, ah));
                    let moved = (at.0 - from.0, at.1 - from.1);
                    let r = resize_rect(Rect::new(x, y, w, h), edge, moved, FLOAT_MIN, room);
                    rect = [r.x, r.y, r.w, r.h];
                }
                if input.released {
                    st.grab = None;
                }
            }
            input.released
        });
        if rect != [f.x, f.y, f.w, f.h] {
            walk.changes.push(Change::Rect(i, rect));
        }
        if released && i + 1 < walk.layout.floating().len() {
            walk.changes.push(Change::Raise(i));
        }
        let st = self.stored(w);
        if st.rect != rect {
            st.rect = rect;
            let mut buf = std::mem::take(&mut self.cx.scratch);
            buf.clear();
            let [x, y, fw, fh] = rect;
            _ = write!(buf, "left: {x}px; top: {y}px; width: {fw}px; height: {fh}px");
            self.doc.set_attr(node, "style", Some(&buf));
            self.cx.scratch = buf;
        }
    }

    /// A dock's tab (a [`Kind::DockTab`], or a hidden panel's side tab), panel number `n` in the stack drawn as
    /// `stack`: its slot, and true when it's clicked. A press on it that moves past [`DRAG_THRESHOLD`] drags it (unless the
    /// layout is locked, or the panel can't move or reorder): the walk's drag says where, until it's let go. A
    /// closable panel's tab in a stack has a close button, and a tab opens its menu on a right click (or Context
    /// Menu, Shift+F10) when tabs have menus.
    #[track_caller]
    pub(crate) fn dock_tab(
        &mut self,
        kind: Kind,
        label: &str,
        n: usize,
        stack: NodeId,
        walk: &mut Walk<'_, '_, 'd>,
    ) -> (u32, bool) {
        let t = self.widget(kind, Some(label));
        self.set_label(t, shown_part(label));
        let slot = self.slot(t);
        let (node, held, input) = (slot.node, slot.held, slot.input);
        let o = walk.layout.options(label);
        let drags = !walk.layout.locked() && (o.movable || o.reorderable);
        let closable = o.closable && !walk.layout.locked();
        let st = self.stored(t);
        if let Some(p) = input.press {
            st.grab = Some((p, p));
            st.moved = false;
        }
        if let (Some(p), Some((from, _))) = (input.drag, st.grab) {
            st.moved |= drags && (p.0 - from.0).hypot(p.1 - from.1) > DRAG_THRESHOLD;
            st.grab = Some((from, p));
        }
        let moved = st.moved;
        let dropped = input.released || !held;
        if moved && let Some((_, at)) = st.grab {
            walk.drag = Some(Dragging { panel: n, at, dropped });
        }
        if dropped {
            st.grab = None;
            st.moved = false;
        }
        self.doc.set_class(node, "dragging", moved && !dropped);
        if kind == Kind::DockTab {
            // Built in the tab each frame, so one that can no longer close loses its button.
            let close = self.inside(t, |ui| {
                closable && {
                    let c = ui.widget(Kind::DockClose, None);
                    ui.slot(c).input.press.is_some()
                }
            });
            if close {
                walk.changes.push(Change::Close(label.to_owned(), CloseScope::This));
                return (t, false);
            }
        }
        if walk.layout.tab_menu() {
            self.dock_tab_menu(node, label, stack, walk);
        }
        (t, input.clicks > 0 && !moved)
    }

    /// Panel `label`'s tab menu, on its tab `tab` in the stack drawn as `stack`: the built-in actions its options
    /// allow (those with nothing to do disabled), then the app's own.
    fn dock_tab_menu(&mut self, tab: NodeId, label: &str, stack: NodeId, walk: &mut Walk<'_, '_, 'd>) {
        let layout = walk.layout;
        let app = &mut *walk.app;
        let chosen = self.context_menu(tab, |ui| {
            let actions = layout.tab_actions(label);
            let mut chosen = None;
            for (k, &(action, text, can)) in actions.iter().enumerate() {
                if k > 0 && matches!(actions[k - 1].0, TabAction::Close(_)) != matches!(action, TabAction::Close(_)) {
                    ui.separator();
                }
                ui.id(text);
                let item = ui.menu_item(text, "");
                ui.doc.set_attr(item.node(), "disabled", (!can).then_some(""));
                if item.clicked() && can {
                    chosen = Some(action);
                }
            }
            ui.app_code(|ui| app.tab_menu(ui, label));
            chosen
        });
        let name = label.to_owned();
        walk.changes.extend(chosen.flatten().map(|action| match action {
            TabAction::Close(scope) => Change::Close(name, scope),
            TabAction::Float if layout.is_floating(label) => Change::DockBack(name),
            TabAction::Float => Change::Float(name, stack),
            TabAction::AutoHide if layout.collapsed_holding(label).is_some() => Change::Pin(name),
            TabAction::AutoHide => Change::Unpin(name, stack),
        }));
    }
}

/// Makes change `c` to `l`, drawn as dock element `dock`: true when it changed.
fn apply(doc: &Document, l: &mut DockLayout, dock: NodeId, c: Change, app: &mut dyn DockApp<'_>) -> bool {
    match c {
        Change::Fraction(path, share) => match path.get_mut(l) {
            Some(Dock::Split { fraction, .. }) => {
                *fraction = share;
                true
            }
            _ => false,
        },
        Change::Select(name) => l.select(&name),
        Change::Rect(i, [x, y, w, h]) => match l.floating_mut().get_mut(i) {
            Some(f) => {
                (f.x, f.y, f.w, f.h) = (x, y, w, h);
                true
            }
            None => false,
        },
        Change::Size(k, size) => match l.collapsed_mut().get_mut(k) {
            Some(c) => {
                c.size = size;
                true
            }
            None => false,
        },
        Change::Raise(i) => l.raise(i),
        Change::Close(name, scope) => !l.close_with(&name, scope, |p| app.may_close(p)).is_empty(),
        Change::Float(name, stack) => {
            float_rect(doc, dock, stack).is_some_and(|(x, y, w, h)| l.float(&name, x, y, w, h))
        }
        Change::DockBack(name) => l.dock_back(&name),
        Change::Unpin(name, stack) => {
            let (Some(r), Some(area)) = (doc.element_rect(stack), doc.element_rect(dock)) else {
                return false;
            };
            let side = Side::nearest(r, area);
            l.unpin(&name, side, if side.upright() { r.w } else { r.h })
        }
        Change::Pin(name) => l.pin(&name),
    }
}
