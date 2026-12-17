//! Tests of what a dock's options let the user do: tabs' menus and close buttons, refused drops, a locked layout,
//! and stacks hidden to the dock's sides and slid out again.

use std::cell::RefCell;
use std::rc::Rc;

use sprig_components::dock::{DockLayout, PanelOptions, Side};
use sprig_document::{Button, FocusFrom, Input, Key, User};

use super::tests_dock::{Docked, docked_with, inside, text_in};
use super::tests_tools::{center, click_on, down, has_class, up};
use super::*;

fn layout(text: &str, defaults: PanelOptions) -> DockLayout {
    let mut l: DockLayout = text.parse().unwrap();
    l.set_defaults(defaults);
    l
}

impl Docked {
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
            .map(|n| (text_in(&self.doc, n), n))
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
    }

    fn right_click(&mut self, n: NodeId) {
        let at = center(&self.doc, n);
        down(&mut self.doc, at, Button::Secondary);
        up(&mut self.doc, at, Button::Secondary);
        self.run();
    }

    fn key(&mut self, key: Key) {
        let user = User::FIRST;
        self.doc.input(
            user,
            Input::Nav {
                key,
                down: true,
                shift: false,
            },
        );
        self.doc.input(
            user,
            Input::Nav {
                key,
                down: false,
                shift: false,
            },
        );
        self.run();
    }
}

#[test]
fn a_tabs_menu_closes_what_its_options_allow() {
    let l = layout("h0.3([X],[A|B|C|D|E])", PanelOptions::new().closable(true))
        .with_options("B", PanelOptions::new())
        .with_options("X", PanelOptions::new().floatable(false));
    let asked = Rc::new(RefCell::new(Vec::new()));
    let a = asked.clone();
    let hooks = DockHooks::new()
        .tab_menu(|ui, doc, popup, panel| {
            if panel == "C" {
                ui.menu_item(doc, popup, "Rename C", "", |_| {});
            }
        })
        .may_close(move |_, p| {
            a.borrow_mut().push(p.to_owned());
            p != "E"
        });
    let mut d = docked_with(l, hooks);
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
    // B isn't closable: it keeps its tab.
    d.choose("Close all to the left");
    assert_eq!(d.layout.peek().to_string(), "h0.3([X],[B|C|D|E])");
    // The app keeps E (unsaved work, say).
    let c = d.tab("C");
    d.right_click(c);
    d.choose("Close all to the right");
    assert_eq!(d.layout.peek().to_string(), "h0.3([X],[B|C|E])");
    assert_eq!(*asked.borrow(), ["A", "D", "E"]);
    // A panel that can't close or float has neither in its menu, and the closes with nothing to do can't be
    // chosen.
    let x = d.tab("X");
    d.right_click(x);
    let items = d.menu_items();
    assert_eq!(
        items.iter().map(|i| i.0.as_str()).collect::<Vec<_>>()[..1],
        ["Close all but this"]
    );
    assert!(items.iter().all(|i| !i.0.starts_with("Float") && i.0 != "Close"));
    assert!(items.iter().all(|&(_, n)| {
        let disabled = d.doc.atoms().get("disabled").unwrap();
        d.doc.tree().element(n).unwrap().attr(disabled).is_some()
    }));
    d.key(Key::Escape);
    // The Context Menu key opens the focused tab's menu.
    let b = d.tab("B");
    d.doc.focus(User::FIRST, Some(b), FocusFrom::Keyboard);
    d.key(Key::ContextMenu);
    let items = d.menu_items();
    assert!(items.iter().any(|i| i.0 == "Float"));
    d.choose("Float");
    assert_eq!(d.layout.peek().floating().len(), 1);
    assert!(d.layout.peek().is_floating("B"));
    // Floating, its menu docks it back.
    let b = d.tab("B");
    d.right_click(b);
    d.choose("Dock");
    assert!(!d.layout.peek().is_floating("B"));
    d.same_as_fresh();
}

#[test]
fn only_closable_tabs_have_a_close_button_and_menus_can_be_turned_off() {
    let mut l = layout("[A|B]", PanelOptions::new());
    l.set_options("B", PanelOptions::new().closable(true));
    l.set_tab_menu(false);
    let mut d = docked_with(l, DockHooks::new());
    assert_eq!(d.all("sp-dock-close").len(), 1);
    assert!(
        d.doc
            .tree()
            .descendants(d.tab("B"))
            .any(|n| has_class(&d.doc, n, "sp-dock-close"))
    );
    // No menu at all.
    assert!(d.all("sp-popup").is_empty());
    let close = d.all("sp-dock-close")[0];
    click_on(&mut d.doc, close);
    d.run();
    assert_eq!(d.layout.peek().to_string(), "[A]");
    d.same_as_fresh();
}

#[test]
fn a_panel_that_cannot_auto_hide_has_no_pin() {
    let l = layout("h0.3([A],[B|C])", PanelOptions::new().auto_hide(true)).with_options("C", PanelOptions::new());
    let d = docked_with(l, DockHooks::new());
    // A's stack has a pin; B's doesn't, since C can't hide.
    let pins = d.all("sp-dock-pin");
    assert_eq!(pins.len(), 1);
    assert_eq!(d.doc.tree().node(pins[0]).parent(), Some(d.stack_of("A")));
}

#[test]
fn a_refused_target_shows_no_hint_and_a_locked_layout_drags_nothing() {
    let mut l: DockLayout = "h0.5(#tools[T|U],#docs[D])".parse().unwrap();
    l.set_defaults(PanelOptions::new().group("tools"));
    l.set_options("D", PanelOptions::new().group("docs"));
    let mut d = docked_with(l, DockHooks::new());
    let before = d.layout.peek().to_string();
    // A tool dragged over the documents' middle: no hint, and let go, nothing moves.
    let (from, to) = (center(&d.doc, d.tab("U")), inside(&d.doc, d.stack_of("D"), 0.5, 0.6));
    down(&mut d.doc, from, Button::Primary);
    d.run();
    d.hover(to);
    d.run();
    assert!(d.all("sp-dock-hint").iter().all(|&h| !has_class(&d.doc, h, "on")));
    up(&mut d.doc, to, Button::Primary);
    d.run();
    assert_eq!(d.layout.peek().to_string(), before);
    // Locked: a tab's drag doesn't start, though a click still shows its panel.
    d.layout.update(|l| l.set_locked(true));
    d.run();
    let (from, to) = (center(&d.doc, d.tab("T")), inside(&d.doc, d.stack_of("T"), 0.5, 0.95));
    down(&mut d.doc, from, Button::Primary);
    d.run();
    d.hover(to);
    d.run();
    assert!(!has_class(&d.doc, d.tab("T"), "dragging"));
    up(&mut d.doc, to, Button::Primary);
    d.run();
    assert_eq!(d.layout.peek().to_string(), before);
    let u = d.tab("U");
    click_on(&mut d.doc, u);
    d.run();
    assert_eq!(d.layout.peek().to_string(), "h0.5(#tools[T|*U],#docs[D])");
}

#[test]
fn a_pinned_stack_hides_to_its_side_and_slides_out() {
    let l = layout("h0.3([A|B],v0.6([C],[D]))", PanelOptions::new().auto_hide(true));
    let mut d = docked_with(l, DockHooks::new());
    let a_body = d.body("A");
    // The left stack's pin hides it to the left side, as wide as it was.
    let pin = d.all("sp-dock-pin")[0];
    click_on(&mut d.doc, pin);
    d.run();
    let now = d.layout.peek();
    assert_eq!(now.collapsed().len(), 1);
    assert_eq!(now.collapsed()[0].side, Side::Left);
    assert_eq!(now.to_string().split(';').next(), Some("v0.6([C],[D])"));
    let strip = d.all("sp-dock-side")[0];
    assert!(has_class(&d.doc, strip, "left"));
    assert!(has_class(&d.doc, d.dock, "side-left"));
    // Its tabs run up the side: taller than wide, each hit where it's drawn, A above B.
    let tabs = d.all("sp-dock-side-tab");
    assert_eq!(tabs.len(), 2);
    let (ra, rb) = (d.doc.drawn_rect(tabs[0]).unwrap(), d.doc.drawn_rect(tabs[1]).unwrap());
    assert!(ra.h > ra.w && ra.w <= 24.5, "{ra:?}");
    assert!(ra.y < rb.y, "A is above B: {ra:?} {rb:?}");
    for &t in &tabs {
        let (x, y) = center(&d.doc, t);
        let hit = d.doc.hit_test(x, y).unwrap();
        assert!(d.doc.tree().ancestors(hit).any(|n| n == t) || hit == t);
    }
    // Its flyout is shut until a tab's click slides it out, showing that panel.
    let fly = d.all("sp-dock-flyout")[0];
    assert!(has_class(&d.doc, fly, "shut") && !has_class(&d.doc, fly, "open"));
    click_on(&mut d.doc, tabs[1]);
    d.run();
    assert!(has_class(&d.doc, fly, "open") && !has_class(&d.doc, fly, "shut"));
    assert!(has_class(&d.doc, tabs[1], "on"));
    assert!(has_class(&d.doc, a_body, "off"));
    assert!(!has_class(&d.doc, d.body("B"), "off"));
    // Opened by a click, it stays when the pointer leaves; Escape slides it back, and it's shut once it has.
    d.hover((600.0, 300.0));
    for _ in 0..60 {
        d.run();
    }
    assert!(has_class(&d.doc, fly, "open"));
    d.doc.focus(User::FIRST, Some(tabs[1]), FocusFrom::Keyboard);
    d.key(Key::Escape);
    assert!(!has_class(&d.doc, fly, "open"));
    for _ in 0..20 {
        d.run();
    }
    assert!(has_class(&d.doc, fly, "shut"));
    // The pointer resting on a tab slides it out, and away a while, back.
    d.hover(center(&d.doc, tabs[0]));
    for _ in 0..30 {
        d.run();
    }
    assert!(has_class(&d.doc, fly, "open"));
    assert!(!has_class(&d.doc, a_body, "off"));
    d.hover((600.0, 300.0));
    for _ in 0..60 {
        d.run();
    }
    assert!(!has_class(&d.doc, fly, "open"));
    // Opened again, a press outside slides it back.
    click_on(&mut d.doc, tabs[0]);
    d.run();
    assert!(has_class(&d.doc, fly, "open"));
    let c = d.body("C");
    click_on(&mut d.doc, c);
    d.run();
    assert!(!has_class(&d.doc, fly, "open"));
    for _ in 0..20 {
        d.run();
    }
    d.same_as_fresh();
    // The flyout's pin docks it back where it was.
    let tabs = d.all("sp-dock-side-tab");
    click_on(&mut d.doc, tabs[0]);
    d.run();
    let pin = d
        .doc
        .tree()
        .descendants(d.all("sp-dock-flyout")[0])
        .find(|&n| has_class(&d.doc, n, "sp-dock-pin"))
        .unwrap();
    click_on(&mut d.doc, pin);
    d.run();
    assert_eq!(d.layout.peek().to_string(), "h0.3([A|B],v0.6([C],[D]))");
    assert!(d.all("sp-dock-side").is_empty());
    assert!(!has_class(&d.doc, d.dock, "side-left"));
    d.same_as_fresh();
}
