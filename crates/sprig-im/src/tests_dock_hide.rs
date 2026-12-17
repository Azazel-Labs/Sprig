//! Tests of what a dock's options let the user do: tabs' menus and close buttons, refused drops, a locked layout,
//! and stacks hidden to the dock's sides and slid out again.

use sprig_components::dock::{DockLayout, PanelOptions, Side};
use sprig_document::{Button, FocusFrom, Key, KeyEvent, Modifiers, User};

use super::tests_tools::{center, click_on, down, has_class, hover, mounted, same, up, update, viewport};
use super::*;

/// A test app: panels show their names, C's tab menu has an item of the app's, and panel `keep` may not close.
#[derive(Default)]
struct App {
    keep: &'static str,
    asked: Vec<String>,
    renamed: u32,
}

impl<'d> DockApp<'d> for App {
    fn panel(&mut self, ui: &mut Ui<'d>, name: &str) {
        ui.text(name);
    }

    fn tab_menu(&mut self, ui: &mut Ui<'d>, name: &str) {
        if name == "C" && ui.menu_item("Rename C", "").clicked() {
            self.renamed += 1;
        }
    }

    fn may_close(&mut self, name: &str) -> bool {
        self.asked.push(name.to_owned());
        name != self.keep
    }
}

struct Docked {
    doc: Document,
    cx: Context,
    layout: DockLayout,
    app: App,
}

impl Docked {
    fn new(layout: DockLayout) -> Docked {
        let (doc, cx) = mounted();
        let mut d = Docked {
            doc,
            cx,
            layout,
            app: App::default(),
        };
        d.run();
        d.run();
        d
    }

    fn run(&mut self) -> bool {
        let mut changed = false;
        let (layout, app) = (&mut self.layout, &mut self.app);
        self.cx.frame(&mut self.doc, |ui| {
            ui.app(|ui| changed = ui.dock_with("dock", layout, app).changed());
        });
        assert!(self.cx.problems().is_empty(), "{:?}", self.cx.problems());
        tests::built_in(&self.doc, &self.cx, "tests_dock_hide.rs");
        update(&mut self.doc);
        changed
    }

    /// Runs `n` frames.
    fn wait(&mut self, n: usize) {
        for _ in 0..n {
            self.run();
        }
    }

    /// The elements with class `class`, in document order.
    fn all(&self, class: &str) -> Vec<NodeId> {
        let root = self.doc.tree().root();
        self.doc
            .tree()
            .descendants(root)
            .filter(|&n| has_class(&self.doc, n, class))
            .collect()
    }

    fn text_in(&self, n: NodeId) -> String {
        let tree = self.doc.tree();
        tree.descendants(n).filter_map(|c| tree.node(c).text()).collect()
    }

    /// The tab of `panel`, in a stack or along a side.
    fn tab(&self, panel: &str) -> NodeId {
        let mut tabs = self.all("sp-dock-tab");
        tabs.extend(self.all("sp-dock-side-tab"));
        tabs.into_iter()
            .find(|&t| self.text_in(t) == panel)
            .unwrap_or_else(|| panic!("no tab {panel}"))
    }

    fn stack_of(&self, panel: &str) -> NodeId {
        let tabs = self.doc.tree().node(self.tab(panel)).parent().unwrap();
        self.doc.tree().node(tabs).parent().unwrap()
    }

    fn dock(&self) -> NodeId {
        self.all("sp-dock")[0]
    }

    /// The open menu's items, by their text.
    fn menu_items(&self) -> Vec<(String, NodeId)> {
        let open = self
            .all("sp-popup")
            .into_iter()
            .find(|&p| has_class(&self.doc, p, "open"))
            .expect("a menu is open");
        self.doc
            .tree()
            .descendants(open)
            .filter(|&n| has_class(&self.doc, n, "sp-mitem"))
            .map(|n| (self.text_in(n), n))
            .collect()
    }

    fn choose(&mut self, item: &str) {
        let (_, n) = self
            .menu_items()
            .into_iter()
            .find(|(t, _)| t == item)
            .unwrap_or_else(|| panic!("no item {item}"));
        click_on(&mut self.doc, n);
        self.run();
        self.run();
    }

    fn right_click(&mut self, n: NodeId) {
        let at = center(&self.doc, n);
        down(&mut self.doc, at, Button::Secondary);
        self.run();
        self.run();
    }

    fn key(&mut self, key: Key) {
        let user = User::FIRST;
        let nav = |down| sprig_document::Input::Nav {
            key,
            down,
            shift: false,
        };
        self.doc.input(user, nav(true));
        self.doc.input(user, nav(false));
        self.run();
        self.run();
    }

    fn same_as_fresh(&self) {
        let (mut doc, mut cx) = mounted();
        let mut layout = self.layout.clone();
        let mut app = App::default();
        for _ in 0..2 {
            cx.frame(&mut doc, |ui| {
                ui.app(|ui| {
                    ui.dock_with("dock", &mut layout, &mut app);
                });
            });
            update(&mut doc);
        }
        same(
            &self.doc.current().unwrap().display_list,
            &doc.frame(viewport()).display_list,
        );
    }
}

fn layout(text: &str, defaults: PanelOptions) -> DockLayout {
    let mut l: DockLayout = text.parse().unwrap();
    l.set_defaults(defaults);
    l
}

fn disabled(doc: &Document, n: NodeId) -> bool {
    let atom = doc.atoms().get("disabled").unwrap();
    doc.tree().element(n).unwrap().attr(atom).is_some()
}

#[test]
fn a_tabs_menu_closes_what_its_options_allow() {
    let l = layout("h0.3([X],[A|B|C|D|E])", PanelOptions::new().closable(true))
        .with_options("B", PanelOptions::new())
        .with_options("X", PanelOptions::new().floatable(false));
    let mut d = Docked::new(l);
    d.app.keep = "E";
    // A right click opens the tab's menu: the built-in items, then the app's.
    let c = d.tab("C");
    d.right_click(c);
    let items: Vec<String> = d.menu_items().into_iter().map(|i| i.0).collect();
    assert_eq!(
        items,
        [
            "Close",
            "Close all but this",
            "Close all to the left",
            "Close all to the right",
            "Close all",
            "Float",
            "Rename C"
        ]
    );
    d.choose("Rename C");
    assert_eq!(d.app.renamed, 1);
    // B isn't closable: it keeps its tab.
    let c = d.tab("C");
    d.right_click(c);
    d.choose("Close all to the left");
    assert_eq!(d.layout.to_string(), "h0.3([X],[B|C|D|E])");
    // The app keeps E (unsaved work, say).
    let c = d.tab("C");
    d.right_click(c);
    d.choose("Close all to the right");
    assert_eq!(d.layout.to_string(), "h0.3([X],[B|C|E])");
    assert_eq!(d.app.asked, ["A", "D", "E"]);
    // A panel that can't close or float has neither in its menu, and the closes with nothing to do can't be
    // chosen.
    let x = d.tab("X");
    d.right_click(x);
    let items = d.menu_items();
    assert_eq!(items[0].0, "Close all but this");
    assert!(items.iter().all(|i| !i.0.starts_with("Float") && i.0 != "Close"));
    assert!(items.iter().all(|&(_, n)| disabled(&d.doc, n)));
    d.key(Key::Escape);
    assert!(d.all("sp-popup").iter().all(|&p| !has_class(&d.doc, p, "open")));
    // The Context Menu key opens the focused tab's menu; so does Shift+F10.
    let b = d.tab("B");
    d.doc.focus(User::FIRST, Some(b), FocusFrom::Keyboard);
    d.key(Key::ContextMenu);
    assert!(d.menu_items().iter().any(|i| i.0 == "Float"));
    d.key(Key::Escape);
    let b = d.tab("B");
    d.doc.focus(User::FIRST, Some(b), FocusFrom::Keyboard);
    let shift = Modifiers::new(true, false, false, false);
    for k in [KeyEvent::down("F10", "F10"), KeyEvent::up("F10", "F10")] {
        d.doc.input(User::FIRST, sprig_document::Input::Key(k.with_mods(shift)));
    }
    d.run();
    d.run();
    d.choose("Float");
    assert!(d.layout.is_floating("B"));
    // Floating, its menu docks it back.
    let b = d.tab("B");
    d.right_click(b);
    d.choose("Dock");
    assert!(!d.layout.is_floating("B"));
    // Docked back into the first stack; in C's stack, Close all keeps what the app keeps.
    assert_eq!(d.layout.to_string(), "h0.3([X|*B],[C|E])");
    let c = d.tab("C");
    d.right_click(c);
    d.choose("Close all");
    assert_eq!(d.layout.to_string(), "h0.3([X|*B],[E])");
    d.same_as_fresh();
}

#[test]
fn only_closable_tabs_have_a_close_button_and_menus_can_be_turned_off() {
    let mut l = layout("[A|B]", PanelOptions::new());
    l.set_options("B", PanelOptions::new().closable(true));
    l.set_tab_menu(false);
    let mut d = Docked::new(l);
    assert_eq!(d.all("sp-dock-close").len(), 1);
    assert!(
        d.doc
            .tree()
            .descendants(d.tab("B"))
            .any(|n| has_class(&d.doc, n, "sp-dock-close"))
    );
    let a = d.tab("A");
    d.right_click(a);
    assert!(d.all("sp-popup").is_empty());
    let close = d.all("sp-dock-close")[0];
    click_on(&mut d.doc, close);
    d.run();
    d.run();
    assert_eq!(d.layout.to_string(), "[A]");
    d.same_as_fresh();
}

#[test]
fn a_panel_that_cannot_auto_hide_has_no_pin() {
    let l = layout("h0.3([A],[B|C])", PanelOptions::new().auto_hide(true)).with_options("C", PanelOptions::new());
    let d = Docked::new(l);
    let pins = d.all("sp-dock-pin");
    assert_eq!(pins.len(), 1);
    assert_eq!(d.doc.tree().node(pins[0]).parent(), Some(d.stack_of("A")));
}

#[test]
fn a_refused_target_shows_no_hint_and_a_locked_layout_drags_nothing() {
    let mut l: DockLayout = "h0.5(#tools[T|U],#docs[D])".parse().unwrap();
    l.set_defaults(PanelOptions::new().group("tools"));
    l.set_options("D", PanelOptions::new().group("docs"));
    let mut d = Docked::new(l);
    let before = d.layout.to_string();
    let inside = |d: &Docked, panel: &str, fy: f32| {
        let r = d.doc.drawn_rect(d.stack_of(panel)).unwrap();
        (r.x + r.w / 2.0, r.y + r.h * fy)
    };
    // A tool dragged over the documents' middle: no hint, and let go, nothing moves.
    let (from, to) = (center(&d.doc, d.tab("U")), inside(&d, "D", 0.6));
    down(&mut d.doc, from, Button::Primary);
    d.run();
    hover(&mut d.doc, to);
    d.run();
    assert!(has_class(&d.doc, d.tab("U"), "dragging"));
    assert!(d.all("sp-dock-hint").iter().all(|&h| !has_class(&d.doc, h, "on")));
    up(&mut d.doc, to);
    d.run();
    assert_eq!(d.layout.to_string(), before);
    // Locked: a tab's drag doesn't start, though a click still shows its panel.
    d.layout.set_locked(true);
    d.run();
    let (from, to) = (center(&d.doc, d.tab("T")), inside(&d, "T", 0.95));
    down(&mut d.doc, from, Button::Primary);
    d.run();
    hover(&mut d.doc, to);
    d.run();
    assert!(!has_class(&d.doc, d.tab("T"), "dragging"));
    up(&mut d.doc, to);
    d.run();
    assert_eq!(d.layout.to_string(), before);
    let u = d.tab("U");
    click_on(&mut d.doc, u);
    d.run();
    assert_eq!(d.layout.to_string(), "h0.5(#tools[T|*U],#docs[D])");
}

#[test]
fn a_pinned_stack_hides_to_its_side_and_slides_out() {
    let l = layout("h0.3([A|B],v0.6([C],[D]))", PanelOptions::new().auto_hide(true));
    let mut d = Docked::new(l);
    // The left stack's pin hides it to the left side, as wide as it was.
    let pin = d.all("sp-dock-pin")[0];
    click_on(&mut d.doc, pin);
    d.run();
    d.run();
    assert_eq!(d.layout.collapsed().len(), 1);
    assert_eq!(d.layout.collapsed()[0].side, Side::Left);
    assert_eq!(d.layout.to_string().split(';').next(), Some("v0.6([C],[D])"));
    let strip = d.all("sp-dock-side")[0];
    assert!(has_class(&d.doc, strip, "left"));
    assert!(has_class(&d.doc, d.dock(), "side-left"));
    // Its tabs run up the side: taller than wide, each hit where it's drawn, A above B.
    let tabs = d.all("sp-dock-side-tab");
    assert_eq!(tabs.len(), 2);
    let (ra, rb) = (d.doc.drawn_rect(tabs[0]).unwrap(), d.doc.drawn_rect(tabs[1]).unwrap());
    assert!(ra.h > ra.w && ra.w <= 24.5, "{ra:?}");
    assert!(ra.y < rb.y, "A is above B: {ra:?} {rb:?}");
    for &t in &tabs {
        let (x, y) = center(&d.doc, t);
        let hit = d.doc.hit_test(x, y).unwrap();
        assert!(hit == t || d.doc.tree().ancestors(hit).any(|n| n == t));
    }
    // Its flyout is shut until a tab's click slides it out, showing that panel.
    let fly = d.all("sp-dock-flyout")[0];
    assert!(has_class(&d.doc, fly, "shut") && !has_class(&d.doc, fly, "open"));
    click_on(&mut d.doc, tabs[1]);
    d.run();
    d.run();
    assert!(has_class(&d.doc, fly, "open") && !has_class(&d.doc, fly, "shut"));
    assert!(has_class(&d.doc, tabs[1], "on"));
    assert_eq!(d.text_in(d.all("sp-dock-flyout-title")[0]), "B");
    // Opened by a click, it stays when the pointer leaves; Escape slides it back, and it's shut once it has.
    hover(&mut d.doc, (600.0, 300.0));
    d.wait(60);
    assert!(has_class(&d.doc, fly, "open"));
    d.key(Key::Escape);
    assert!(!has_class(&d.doc, fly, "open"));
    d.wait(20);
    assert!(has_class(&d.doc, fly, "shut"));
    // The pointer resting on a tab slides it out, and away a while, back.
    let at = center(&d.doc, tabs[0]);
    hover(&mut d.doc, at);
    d.wait(30);
    assert!(has_class(&d.doc, fly, "open"));
    assert_eq!(d.text_in(d.all("sp-dock-flyout-title")[0]), "A");
    hover(&mut d.doc, (600.0, 300.0));
    d.wait(60);
    assert!(!has_class(&d.doc, fly, "open"));
    // Opened again, a press outside slides it back.
    click_on(&mut d.doc, tabs[0]);
    d.run();
    d.run();
    assert!(has_class(&d.doc, fly, "open"));
    let c = d.stack_of("C");
    click_on(&mut d.doc, c);
    d.run();
    d.run();
    assert!(!has_class(&d.doc, fly, "open"));
    d.wait(20);
    d.same_as_fresh();
    // The flyout's pin docks it back where it was.
    click_on(&mut d.doc, tabs[0]);
    d.run();
    d.run();
    let pin = d
        .doc
        .tree()
        .descendants(fly)
        .find(|&n| has_class(&d.doc, n, "sp-dock-pin"))
        .unwrap();
    click_on(&mut d.doc, pin);
    d.run();
    d.run();
    assert_eq!(d.layout.to_string(), "h0.3([A|B],v0.6([C],[D]))");
    assert!(d.all("sp-dock-side").is_empty());
    assert!(!has_class(&d.doc, d.dock(), "side-left"));
    d.same_as_fresh();
}
