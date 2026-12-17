//! Tests of the retained dock: tabs chosen and dragged between stacks, splitters, panels' content kept as they
//! move, and that a layout changed live draws as the same layout built from scratch.

use std::cell::Cell;
use std::rc::Rc;

use sprig_components::dock::{DockLayout, DropZone};
use sprig_document::{Button, Input, Pointer, User};

use super::tests_tools::{center, click_on, down, has_class, mounted, run, same, up, viewport};
use super::*;

const START: &str = "h0.5([A|B],[C])";

/// A dock of `layout` filling the UI, whose panels show their names, and how many times a panel was built.
pub(super) struct Docked {
    pub(super) doc: Document,
    pub(super) ui: Ui,
    pub(super) layout: Var<DockLayout>,
    pub(super) dock: NodeId,
    built: Rc<Cell<u32>>,
}

fn docked(layout: &str) -> Docked {
    docked_with(layout.parse().unwrap(), DockHooks::new())
}

/// A dock of `layout`, with the app's `hooks`, filling the UI.
pub(super) fn docked_with(layout: DockLayout, hooks: DockHooks) -> Docked {
    let (mut doc, mut ui) = mounted();
    doc.set_stylesheet(
        "fill",
        "#ui, .sp-root { height: 600px; display: flex; flex-direction: column }",
    );
    let layout = ui.var(layout);
    let built = Rc::new(Cell::new(0));
    let b = built.clone();
    let root = ui.root();
    let dock = ui.dock_with(&mut doc, root, &layout, hooks, move |ui, doc, body, name| {
        b.set(b.get() + 1);
        ui.label(doc, body, &format!("{name} panel"));
    });
    run(&mut ui, &mut doc);
    Docked {
        doc,
        ui,
        layout,
        dock,
        built,
    }
}

impl Docked {
    pub(super) fn run(&mut self) {
        run(&mut self.ui, &mut self.doc);
    }

    /// The elements under the dock with `class`, in order.
    pub(super) fn all(&self, class: &str) -> Vec<NodeId> {
        self.doc
            .tree()
            .descendants(self.dock)
            .filter(|&n| has_class(&self.doc, n, class))
            .collect()
    }

    /// Panel `name`'s tab.
    pub(super) fn tab(&self, name: &str) -> NodeId {
        self.all("sp-dock-tab")
            .into_iter()
            .find(|&t| text_in(&self.doc, t) == name)
            .unwrap_or_else(|| panic!("no tab {name}"))
    }

    /// Panel `name`'s body: the one with its label in it.
    pub(super) fn body(&self, name: &str) -> NodeId {
        let label = format!("{name} panel");
        self.all("sp-dock-body")
            .into_iter()
            .find(|&b| text_in(&self.doc, b) == label)
            .unwrap_or_else(|| panic!("no body {name}"))
    }

    /// The stack panel `name`'s tab is in.
    pub(super) fn stack_of(&self, name: &str) -> NodeId {
        let tabs = self.doc.tree().node(self.tab(name)).parent().unwrap();
        self.doc.tree().node(tabs).parent().unwrap()
    }

    /// Presses `from`, drags to `to` and lets go there, running the UI at each step.
    pub(super) fn press_drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        down(&mut self.doc, from, Button::Primary);
        self.run();
        self.hover(to);
        self.run();
        up(&mut self.doc, to, Button::Primary);
        self.run();
    }

    pub(super) fn hover(&mut self, (x, y): (f32, f32)) {
        self.doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(x, y)));
    }

    /// Drags `name`'s tab to `to`, running the UI at each step, and checks the hint and ghost on the way.
    pub(super) fn drag(&mut self, name: &str, to: (f32, f32)) {
        let tab = self.tab(name);
        let from = center(&self.doc, tab);
        down(&mut self.doc, from, Button::Primary);
        self.run();
        self.hover(((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0));
        self.run();
        self.hover(to);
        self.run();
        assert!(has_class(&self.doc, tab, "dragging"));
        let ghost = self.all("sp-dock-ghost")[0];
        assert!(has_class(&self.doc, ghost, "on"));
        up(&mut self.doc, to, Button::Primary);
        self.run();
        assert!(!has_class(&self.doc, self.all("sp-dock-ghost")[0], "on"));
        assert!(self.all("sp-dock-hint").iter().all(|&h| !has_class(&self.doc, h, "on")));
    }

    /// Checks the dock draws as its layout built from scratch, with the pointer away.
    pub(super) fn same_as_fresh(&mut self) {
        // Nothing hovered, as in the fresh one.
        self.hover((-10.0, -10.0));
        self.run();
        let fresh = {
            let mut d = docked_with(self.layout.peek(), DockHooks::new());
            d.doc.frame(viewport()).display_list
        };
        same(&self.doc.frame(viewport()).display_list, &fresh);
    }
}

/// The text drawn in `n`.
pub(super) fn text_in(doc: &Document, n: NodeId) -> String {
    doc.tree()
        .descendants(n)
        .filter_map(|t| doc.tree().get(t)?.text())
        .collect()
}

/// The point at fractions `fx`, `fy` across and down element `n`.
pub(super) fn inside(doc: &Document, n: NodeId, fx: f32, fy: f32) -> (f32, f32) {
    let r = doc.drawn_rect(n).unwrap();
    (r.x + r.w * fx, r.y + r.h * fy)
}

#[test]
fn a_dock_shows_its_layout_and_builds_each_panel_once() {
    let d = docked(START);
    assert_eq!(d.all("sp-dock-stack").len(), 2);
    assert_eq!(d.all("sp-dock-tab").len(), 3);
    assert_eq!(d.built.get(), 3);
    assert!(has_class(&d.doc, d.tab("A"), "on"));
    assert!(!has_class(&d.doc, d.body("A"), "off"));
    assert!(has_class(&d.doc, d.body("B"), "off"));
    assert_ne!(d.stack_of("A"), d.stack_of("C"));
}

#[test]
fn a_tabs_click_shows_its_panel_without_building_anything_again() {
    let mut d = docked(START);
    let counts = d.ui.counts();
    let (tab, a, b) = (d.tab("B"), d.body("A"), d.body("B"));
    click_on(&mut d.doc, tab);
    d.run();
    assert_eq!(d.layout.peek().to_string(), "h0.5([A|*B],[C])");
    assert!(has_class(&d.doc, a, "off"));
    assert!(!has_class(&d.doc, b, "off"));
    assert_eq!(d.tab("B"), tab, "a click doesn't build the frame again");
    assert_eq!((d.built.get(), d.ui.counts()), (3, counts));
    d.same_as_fresh();
}

#[test]
fn tabs_dragged_between_stacks_dock_where_they_are_let_go() {
    let mut d = docked(START);
    let (stack_c, a) = (d.stack_of("C"), d.body("A"));
    let to = inside(&d.doc, stack_c, 0.92, 0.5);
    d.drag("A", to);
    let mut want: DockLayout = START.parse().unwrap();
    want.dock("A", "C", DropZone::Right);
    assert_eq!(d.layout.peek(), want);
    assert_eq!(d.layout.peek().to_string(), "h0.5([B],h0.5([C],[A]))");
    assert_eq!(d.body("A"), a, "the panel keeps its content");
    assert_eq!(d.stack_of("A"), d.doc.tree().node(a).parent().unwrap());
    assert_eq!(d.built.get(), 3);
    d.same_as_fresh();

    // Into the middle of a stack: it joins its tabs.
    let to = inside(&d.doc, d.stack_of("B"), 0.5, 0.6);
    d.drag("C", to);
    assert_eq!(d.layout.peek().to_string(), "h0.5([B|*C],[A])");
    assert_eq!(d.built.get(), 3);
    d.same_as_fresh();
}

#[test]
fn a_tab_let_go_where_it_was_changes_nothing() {
    let mut d = docked(START);
    let tab = d.tab("A");
    let to = inside(&d.doc, tab, 0.3, 0.5);
    d.drag("A", (to.0 - 4.0, to.1));
    assert_eq!(d.layout.peek().to_string(), START);
    d.same_as_fresh();
}

#[test]
fn a_tab_let_go_over_its_own_panel_floats_and_docks_back() {
    let mut d = docked(START);
    let counts = d.ui.counts();
    let (stack, a) = (d.stack_of("A"), d.body("A"));
    let to = inside(&d.doc, stack, 0.5, 0.6);
    d.drag("A", to);
    let f = d.layout.peek().floating()[0].clone();
    assert_eq!(d.layout.peek().to_string().split(';').next(), Some("h0.5([B],[C])"));
    let float = d.all("sp-dock-float")[0];
    let (dock, r) = (d.doc.drawn_rect(d.dock).unwrap(), d.doc.drawn_rect(float).unwrap());
    assert_eq!((r.x, r.y, r.w, r.h), (dock.x + f.x, dock.y + f.y, f.w, f.h));
    assert_eq!(d.body("A"), a, "the panel keeps its content");
    assert_eq!(d.built.get(), 3);
    d.same_as_fresh();

    // Its bar moves it, and its corner sizes it, without building anything again.
    let bar = d.all("sp-dock-float-bar")[0];
    let from = center(&d.doc, bar);
    d.press_drag(from, (from.0 - 30.0, from.1 - 20.0));
    let edges = d.all("sp-edge");
    assert_eq!(edges.len(), 8, "every edge and corner sizes it");
    let grip = edges[7];
    let from = center(&d.doc, grip);
    d.press_drag(from, (from.0 - 50.0, from.1 - 40.0));
    let moved = d.layout.peek().floating()[0].clone();
    assert_eq!(
        (moved.x, moved.y, moved.w, moved.h),
        (f.x - 30.0, f.y - 20.0, f.w - 50.0, f.h - 40.0)
    );
    // Its top left corner moves the top and left sides, the bottom right staying.
    let corner = edges[4];
    let from = center(&d.doc, corner);
    d.press_drag(from, (from.0 + 10.0, from.1 + 6.0));
    let moved = d.layout.peek().floating()[0].clone();
    assert_eq!(
        (moved.x, moved.y, moved.w, moved.h),
        (f.x - 20.0, f.y - 14.0, f.w - 60.0, f.h - 46.0)
    );
    assert_eq!(d.all("sp-dock-float")[0], float);
    let r = d.doc.drawn_rect(float).unwrap();
    assert_eq!(
        (r.x, r.y, r.w, r.h),
        (dock.x + moved.x, dock.y + moved.y, moved.w, moved.h)
    );
    d.same_as_fresh();

    // Docked back onto C's tabs, and the window goes.
    let c = d.doc.drawn_rect(d.tab("C")).unwrap();
    d.drag("A", (c.x + c.w + 20.0, c.y + c.h / 2.0));
    assert_eq!(d.layout.peek().to_string(), "h0.5([B],[C|*A])");
    assert!(d.all("sp-dock-float").is_empty());
    assert_eq!((d.body("A"), d.built.get()), (a, 3));
    d.same_as_fresh();
    assert_eq!(d.ui.counts(), counts, "nothing left behind");
}

#[test]
fn floating_windows_come_to_the_top_when_their_bar_is_let_go() {
    let mut d = docked("[A];f10,10,200,150[B];f60,40,200,150[C]");
    let bars = d.all("sp-dock-float-bar");
    assert_eq!(bars.len(), 2);
    // B's bar, where C doesn't cover it.
    let r = d.doc.drawn_rect(bars[0]).unwrap();
    let at = (r.x + 20.0, r.y + r.h / 2.0);
    d.press_drag(at, at);
    assert_eq!(d.layout.peek().to_string(), "[A];f60,40,200,150[C];f10,10,200,150[B]");
    assert_eq!(d.built.get(), 3);
    d.same_as_fresh();
}

#[test]
fn a_splitters_drag_goes_into_the_layout() {
    let mut d = docked(START);
    let bar = d.all("sp-splitter")[0];
    let tab = d.tab("A");
    let from = center(&d.doc, bar);
    down(&mut d.doc, from, Button::Primary);
    d.run();
    d.hover((from.0 - 180.0, from.1));
    d.run();
    up(&mut d.doc, (from.0 - 180.0, from.1), Button::Primary);
    d.run();
    let Dock::Split { fraction, .. } = d.layout.peek().root().clone() else {
        panic!("no split");
    };
    assert!((fraction - 0.3).abs() < 0.02, "{fraction}");
    assert_eq!(d.tab("A"), tab, "a splitter's drag doesn't build the frame again");
    d.same_as_fresh();
}

#[test]
fn a_layout_set_by_the_app_is_followed_and_leaves_nothing_behind() {
    let mut d = docked(START);
    let counts = d.ui.counts();
    let a = d.body("A");
    for layout in ["v0.3([C],h0.6([B],[A]))", "[A]", "h0.4([A|C],[B|*D])", START] {
        d.layout.set(layout.parse().unwrap());
        d.run();
        assert_eq!(d.all("sp-dock-tab").len(), d.layout.peek().panels().len());
        d.same_as_fresh();
    }
    assert_eq!(d.body("A"), a);
    assert_eq!(d.built.get(), 4, "D was built when it came, and none again");
    let (binds, handlers, _) = d.ui.counts();
    // D's body stays, with what it bound.
    assert!(binds >= counts.0 && handlers >= counts.1);
    let with_d = d.ui.counts();
    for _ in 0..3 {
        d.layout.set("h0.4([A|C],[B|*D])".parse().unwrap());
        d.run();
        d.layout.set(START.parse().unwrap());
        d.run();
    }
    assert_eq!(d.ui.counts(), with_d, "rebuilding the frame leaves nothing behind");
}
