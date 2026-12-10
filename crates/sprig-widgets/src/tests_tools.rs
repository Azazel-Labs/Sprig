//! Tests of the tool controls: what input does to each, and that a UI changed live draws as one built afresh with
//! the same values.

use std::cell::Cell;
use std::rc::Rc;

use sprig_components::{self as c, Made};
use sprig_document::{Button, DisplayList, Input, Key, Pointer, User, Viewport};

use super::*;
use crate::basic::drawn_rect;

const PAGE: &str = r#"<html><head><style>body { margin: 0 }</style></head><body><div id="ui"></div></body></html>"#;

pub(super) fn viewport() -> Viewport {
    Viewport {
        width: 900.0,
        height: 600.0,
        auto_height: false,
    }
}

pub(super) fn mounted() -> (Document, Ui) {
    let mut doc = Document::from_html("tools.html", PAGE);
    let root = doc.element_by_id("ui").unwrap();
    let ui = Ui::mount(&mut doc, root).unwrap();
    // Transitions run on in a page changed live and not in a fresh one: these tests compare the two.
    doc.set_stylesheet(
        "still",
        ".sp-root * { transition: none } .sp-log { height: 120px; flex: none }",
    );
    (doc, ui)
}

/// Handles the input, updates the page, and checks the live frame draws as one of the same page from scratch.
pub(super) fn run(ui: &mut Ui, doc: &mut Document) {
    ui.update(doc);
    doc.update(viewport());
    let live = doc.current().unwrap().display_list.clone();
    same(&live, &doc.frame(viewport()).display_list);
}

pub(super) fn same(a: &DisplayList, b: &DisplayList) {
    if a == b {
        return;
    }
    let at = a
        .cmds
        .iter()
        .zip(&b.cmds)
        .position(|(x, y)| x != y)
        .unwrap_or(a.cmds.len().min(b.cmds.len()));
    let from = at.saturating_sub(2);
    panic!(
        "the lists part at command {at} of {} and {}:\n{:#?}\nand\n{:#?}",
        a.cmds.len(),
        b.cmds.len(),
        &a.cmds[from..(at + 3).min(a.cmds.len())],
        &b.cmds[from..(at + 3).min(b.cmds.len())]
    );
}

pub(super) fn center(doc: &Document, n: NodeId) -> (f32, f32) {
    let r = drawn_rect(doc, n).unwrap();
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

pub(super) fn down(doc: &mut Document, (x, y): (f32, f32), button: Button) {
    let p = Pointer::mouse(x, y);
    doc.input(User::FIRST, Input::PointerMove(p));
    doc.input(User::FIRST, Input::PointerDown { pointer: p, button });
}

pub(super) fn up(doc: &mut Document, (x, y): (f32, f32), button: Button) {
    let p = Pointer::mouse(x, y);
    doc.input(User::FIRST, Input::PointerMove(p));
    doc.input(User::FIRST, Input::PointerUp { pointer: p, button });
}

pub(super) fn click(doc: &mut Document, at: (f32, f32)) {
    down(doc, at, Button::Primary);
    up(doc, at, Button::Primary);
}

pub(super) fn click_on(doc: &mut Document, n: NodeId) {
    let at = center(doc, n);
    click(doc, at);
}

pub(super) fn hover_on(doc: &mut Document, n: NodeId) {
    let (x, y) = center(doc, n);
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(x, y)));
}

pub(super) fn key(doc: &mut Document, key: Key) {
    for down in [true, false] {
        doc.input(
            User::FIRST,
            Input::Nav {
                key,
                down,
                shift: false,
            },
        );
    }
}

pub(super) fn has_class(doc: &Document, n: NodeId, class: &str) -> bool {
    menus::has_class(doc, n, class)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shadow {
    Off,
    Hard,
    Soft,
}

const SHADOWS: &[(Shadow, &str)] = &[(Shadow::Off, "Off"), (Shadow::Hard, "Hard"), (Shadow::Soft, "Soft")];

/// What the editor-like test UI shows.
#[derive(Clone, Debug, PartialEq)]
struct Tools {
    on: bool,
    speed: f32,
    count: i32,
    pos: [f32; 3],
    pick: usize,
    long: usize,
    shadow: Shadow,
    tab: usize,
    split: f32,
    more: bool,
    selected: Option<u32>,
    world: bool,
    snap: bool,
    log: Vec<(Level, String)>,
}

impl Default for Tools {
    fn default() -> Tools {
        Tools {
            on: false,
            speed: 1.0,
            count: 3,
            pos: [1.0, 2.0, 3.0],
            pick: 0,
            long: 0,
            shadow: Shadow::Soft,
            tab: 0,
            split: 0.3,
            more: true,
            selected: None,
            world: true,
            snap: false,
            log: (0..40).map(|i| (Level::Info, format!("line {i}"))).collect(),
        }
    }
}

/// The values the test UI follows.
struct Model {
    on: Var<bool>,
    speed: Var<f32>,
    count: Var<i32>,
    pos: Var<[f32; 3]>,
    pick: Var<usize>,
    long: Var<usize>,
    shadow: Var<Shadow>,
    tab: Var<usize>,
    split: Var<f32>,
    more: Var<bool>,
    selected: Var<Option<u32>>,
    world: Var<bool>,
    snap: Var<bool>,
    log: Var<Vec<(Level, String)>>,
    news: Rc<Cell<u32>>,
}

impl Model {
    fn new(ui: &Ui, t: &Tools) -> Model {
        Model {
            on: ui.var(t.on),
            speed: ui.var(t.speed),
            count: ui.var(t.count),
            pos: ui.var(t.pos),
            pick: ui.var(t.pick),
            long: ui.var(t.long),
            shadow: ui.var(t.shadow),
            tab: ui.var(t.tab),
            split: ui.var(t.split),
            more: ui.var(t.more),
            selected: ui.var(t.selected),
            world: ui.var(t.world),
            snap: ui.var(t.snap),
            log: ui.var(t.log.clone()),
            news: Rc::default(),
        }
    }

    fn set(&self, t: &Tools) {
        self.on.set(t.on);
        self.speed.set(t.speed);
        self.count.set(t.count);
        self.pos.set(t.pos);
        self.pick.set(t.pick);
        self.long.set(t.long);
        self.shadow.set(t.shadow);
        self.tab.set(t.tab);
        self.split.set(t.split);
        self.more.set(t.more);
        self.selected.set(t.selected);
        self.world.set(t.world);
        self.snap.set(t.snap);
        self.log.set(t.log.clone());
    }

    fn get(&self) -> Tools {
        Tools {
            on: self.on.peek(),
            speed: self.speed.peek(),
            count: self.count.peek(),
            pos: self.pos.peek(),
            pick: self.pick.peek(),
            long: self.long.peek(),
            shadow: self.shadow.peek(),
            tab: self.tab.peek(),
            split: self.split.peek(),
            more: self.more.peek(),
            selected: self.selected.peek(),
            world: self.world.peek(),
            snap: self.snap.peek(),
            log: self.log.peek(),
        }
    }
}

/// What the tests click on.
struct Nodes {
    file: NodeId,
    edit: NodeId,
    new: NodeId,
    recent: NodeId,
    snap: NodeId,
    tool: NodeId,
    tooltip: NodeId,
    world: NodeId,
    camera: Option<NodeId>,
    speed: NodeId,
    pos: NodeId,
    pick: NodeId,
    long: NodeId,
    tabs: NodeId,
    first: NodeId,
    status: NodeId,
}

/// Builds the editor-like test UI.
fn build(ui: &mut Ui, doc: &mut Document, m: &Model) -> Nodes {
    let root = ui.root();
    let app = ui.app(doc, root);
    let bar = ui.menu_bar(doc, app);
    let file = ui.menu(doc, bar, "File");
    let news = m.news.clone();
    let new = ui.menu_item(doc, file, "New", "Ctrl+N", move |_| news.set(news.get() + 1));
    let recent = ui.menu(doc, file, "Recent");
    ui.menu_item(doc, recent, "a.scene", "", |_| {});
    let edit = ui.menu(doc, bar, "Edit");
    let snap = ui.menu_check(doc, edit, "Snap", "", &m.snap);
    let tools = ui.toolbar(doc, app);
    let (on, on2) = (m.on.clone(), m.on.clone());
    let tool = ui
        .icon(icons::MOVE)
        .tool(doc, tools, "", move || on.get(), move |_| on2.update(|o| *o = !*o));
    ui.tool_separator(doc, tools);
    ui.icon("A").tool(doc, tools, "Text", || false, |_| {});
    let (left, right) = ui.split_h(doc, app, &m.split);
    let tree = ui.tree_view(doc, left, &m.selected);
    let camera = Rc::new(Cell::new(None));
    let cam = camera.clone();
    let world = ui
        .icon(icons::GROUP)
        .tree_item(doc, &tree, "World", 1, Some(&m.world), move |ui, doc, t| {
            cam.set(Some(ui.icon(icons::CAMERA).tree_item(
                doc,
                t,
                "Camera",
                2,
                None,
                |_, _, _| {},
            )));
            ui.tree_item(doc, t, "Sun", 3, None, |_, _, _| {});
        });
    ui.tree_item(doc, &tree, "Crates", 4, None, |_, _, _| {});
    let props = ui.props(doc, right);
    let row = ui.prop(doc, props, "Speed");
    let speed = ui.drag(doc, row, "", &m.speed, DragSpec::default().speed(0.01).decimals(2));
    let row = ui.prop(doc, props, "Count");
    ui.drag_int(doc, row, "", &m.count, DragSpec::int());
    let row = ui.prop(doc, props, "Position");
    let pos = ui.vec3(doc, row, "", &m.pos, DragSpec::default().decimals(1));
    let row = ui.prop(doc, props, "On");
    ui.toggle(doc, row, "", &m.on);
    let more = ui.prop_group(doc, props, "More", &m.more);
    let row = ui.prop(doc, more, "Pick");
    let pick = ui.combo(doc, row, "", &m.pick, &["One", "Two", "Three"]);
    let row = ui.prop(doc, more, "Long");
    let items: Vec<String> = (0..12).map(|i| format!("Item {i}")).collect();
    let long = ui.combo(doc, row, "", &m.long, &items);
    let row = ui.prop(doc, more, "Shadows");
    ui.combo_enum(doc, row, "", &m.shadow, SHADOWS);
    let tabs = ui.tabs(doc, right, &["Log", "Stats"], &m.tab);
    let (tab, log) = (m.tab.clone(), m.log.clone());
    ui.show_if(
        doc,
        right,
        move || tab.get() == 0,
        move |ui, doc, parent| {
            ui.log(doc, parent, &log, |(level, text), out| {
                out.push_str(text);
                *level
            });
        },
    );
    let tab = m.tab.clone();
    ui.show_if(
        doc,
        right,
        move || tab.get() == 1,
        |ui, doc, parent| {
            ui.label(doc, parent, "Stats");
        },
    );
    let status = ui.status_bar(doc, app);
    let s = m.selected.clone();
    ui.text(doc, status, move || format!("Selected: {:?}", s.get()));
    let tooltip = ui.tooltip(doc, app, tool, "Move things");
    let split = doc.tree().get(left).and_then(|n| n.parent()).unwrap();
    Nodes {
        file: doc.tree().get(file).and_then(|n| n.parent()).unwrap(),
        edit: doc.tree().get(edit).and_then(|n| n.parent()).unwrap(),
        new,
        recent: doc.tree().get(recent).and_then(|n| n.parent()).unwrap(),
        snap,
        tool,
        tooltip,
        world,
        camera: camera.get(),
        speed,
        pos,
        pick,
        long,
        tabs,
        first: split,
        status,
    }
}

/// A fresh document and UI built with `t`, updated until its log has rows: what a live one has to draw too.
fn fresh(t: &Tools) -> DisplayList {
    let (mut doc, mut ui) = mounted();
    let m = Model::new(&ui, t);
    build(&mut ui, &mut doc, &m);
    for _ in 0..3 {
        run(&mut ui, &mut doc);
    }
    doc.current().unwrap().display_list.clone()
}

/// A live test UI, updated until its log has rows.
fn live() -> (Document, Ui, Model, Nodes) {
    let (mut doc, mut ui) = mounted();
    let m = Model::new(&ui, &Tools::default());
    let n = build(&mut ui, &mut doc, &m);
    for _ in 0..3 {
        run(&mut ui, &mut doc);
    }
    (doc, ui, m, n)
}

#[test]
fn a_tool_ui_changed_live_draws_what_a_fresh_one_does() {
    let (mut doc, mut ui, m, _) = live();
    let mut t = Tools::default();
    same(&doc.current().unwrap().display_list, &fresh(&t));
    let steps: [fn(&mut Tools); 9] = [
        |t| t.speed = 2.5,
        |t| {
            t.count = 7;
            t.pos = [4.0, 5.5, -1.0];
        },
        |t| {
            t.on = true;
            t.snap = true;
        },
        |t| {
            t.pick = 2;
            t.long = 11;
            t.shadow = Shadow::Off;
        },
        |t| t.split = 0.5,
        |t| t.more = false,
        |t| {
            t.selected = Some(2);
            t.world = false;
        },
        |t| t.log.extend((40..60).map(|i| (Level::Warn, format!("line {i}")))),
        |t| {
            t.tab = 1;
            t.world = true;
            t.more = true;
        },
    ];
    for step in steps {
        step(&mut t);
        m.set(&t);
        // A log scrolled to its end gets there an update after its lines are laid out.
        for _ in 0..3 {
            run(&mut ui, &mut doc);
        }
        same(&doc.current().unwrap().display_list, &fresh(&t));
    }
}

#[test]
fn drag_fields_scrub_and_type() {
    let (mut doc, mut ui, m, n) = live();
    let made = Made::find(&doc, n.speed, &c::DRAG);
    let (num, edit) = (made.handle.unwrap(), made.body.unwrap());
    // Dragged 50 px right: 0.5 more, at 0.01 a pixel; the click it ends with doesn't open the text field.
    let at = center(&doc, num);
    down(&mut doc, at, Button::Primary);
    run(&mut ui, &mut doc);
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(at.0 + 50.0, at.1)));
    run(&mut ui, &mut doc);
    assert_eq!(m.speed.peek(), 1.5);
    up(&mut doc, (at.0 + 50.0, at.1), Button::Primary);
    run(&mut ui, &mut doc);
    assert!(!has_class(&doc, n.speed, "editing"));
    // A click without moving opens it, focused, with the value in it; Enter sets what was typed.
    click(&mut doc, at);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, n.speed, "editing"));
    assert_eq!(doc.value(edit), Some("1.50"));
    run(&mut ui, &mut doc);
    assert_eq!(doc.focused(User::FIRST), Some(edit));
    doc.input(User::FIRST, Input::Text("2.345"));
    key(&mut doc, Key::Enter);
    run(&mut ui, &mut doc);
    assert_eq!(m.speed.peek(), 2.35, "rounded to its two digits");
    assert!(!has_class(&doc, n.speed, "editing"));
    run(&mut ui, &mut doc);
    assert_eq!(doc.focused(User::FIRST), Some(num), "the focus goes back to the number");
    // Enter opens it too, and Escape drops what was typed.
    key(&mut doc, Key::Enter);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert_eq!(doc.focused(User::FIRST), Some(edit), "Enter opens it too");
    doc.input(User::FIRST, Input::Text("9"));
    key(&mut doc, Key::Escape);
    run(&mut ui, &mut doc);
    assert_eq!(m.speed.peek(), 2.35);
    assert!(!has_class(&doc, n.speed, "editing"));
    // Leaving the field sets what it holds.
    click(&mut doc, at);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    doc.input(User::FIRST, Input::Text("3"));
    click_on(&mut doc, n.tool);
    run(&mut ui, &mut doc);
    assert_eq!(m.speed.peek(), 3.0);
    assert!(!has_class(&doc, n.speed, "editing"));
    run(&mut ui, &mut doc);
    same(&doc.current().unwrap().display_list, &fresh(&m.get()));
}

#[test]
fn a_vectors_fields_have_their_axes_and_scrub_their_own_number() {
    let (mut doc, mut ui, m, n) = live();
    let fields = Made::find(&doc, n.pos, &c::VEC).body.unwrap();
    let drags: Vec<NodeId> = doc.tree().children(fields).collect();
    assert_eq!(drags.len(), 3);
    for (d, axis) in drags.iter().zip(["x", "y", "z"]) {
        assert!(has_class(&doc, *d, axis));
        assert!(has_class(&doc, *d, "nolabel"));
    }
    let num = Made::find(&doc, drags[1], &c::DRAG).handle.unwrap();
    let at = center(&doc, num);
    down(&mut doc, at, Button::Primary);
    run(&mut ui, &mut doc);
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(at.0 + 20.0, at.1)));
    run(&mut ui, &mut doc);
    up(&mut doc, (at.0 + 20.0, at.1), Button::Primary);
    run(&mut ui, &mut doc);
    assert_eq!(m.pos.peek(), [1.0, 2.2, 3.0], "0.01 a pixel");
}

#[test]
fn menus_open_switch_and_close() {
    let (mut doc, mut ui, m, n) = live();
    let head = |doc: &Document, menu: NodeId| Made::find(doc, menu, &c::MENU).handle.unwrap();
    let file_head = head(&doc, n.file);
    click_on(&mut doc, file_head);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, n.file, "open"));
    // While one's open, the pointer on another's header opens that one instead.
    let edit_head = head(&doc, n.edit);
    hover_on(&mut doc, edit_head);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, n.edit, "open") && !has_class(&doc, n.file, "open"));
    run(&mut ui, &mut doc);
    // Choosing an item runs it and closes the menus.
    click_on(&mut doc, n.snap);
    run(&mut ui, &mut doc);
    assert!(m.snap.peek());
    assert!(has_class(&doc, n.snap, "on"));
    assert!(!has_class(&doc, n.edit, "open"));
    // A submenu opens with the pointer on its header, and closes with the pointer on another item.
    click_on(&mut doc, file_head);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    let recent_head = head(&doc, n.recent);
    hover_on(&mut doc, recent_head);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, n.recent, "open"));
    let (sub, head) = (
        drawn_rect(&doc, Made::find(&doc, n.recent, &c::MENU).body.unwrap()).unwrap(),
        drawn_rect(&doc, recent_head).unwrap(),
    );
    assert!(sub.x >= head.x + head.w - 1.0, "beside: {sub:?} {head:?}");
    hover_on(&mut doc, n.new);
    run(&mut ui, &mut doc);
    assert!(!has_class(&doc, n.recent, "open") && has_class(&doc, n.file, "open"));
    click_on(&mut doc, n.new);
    run(&mut ui, &mut doc);
    assert_eq!(m.news.get(), 1);
    assert!(!has_class(&doc, n.file, "open"));
    // A press outside, or Escape, closes it.
    click_on(&mut doc, file_head);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    click_on(&mut doc, n.status);
    run(&mut ui, &mut doc);
    assert!(!has_class(&doc, n.file, "open"));
    click_on(&mut doc, file_head);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, n.file, "open"));
    key(&mut doc, Key::Escape);
    run(&mut ui, &mut doc);
    assert!(!has_class(&doc, n.file, "open"));
}

#[test]
fn pickers_pick_and_close() {
    let (mut doc, mut ui, m, n) = live();
    let made = Made::find(&doc, n.pick, &c::COMBO);
    let (button, popup) = (made.handle.unwrap(), made.body.unwrap());
    click_on(&mut doc, button);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, popup, "open"));
    let options: Vec<NodeId> = doc.tree().children(popup).collect();
    assert_eq!(options.len(), 3);
    assert!(has_class(&doc, options[0], "on"));
    // Under its button, at least as wide.
    let (b, p) = (drawn_rect(&doc, button).unwrap(), drawn_rect(&doc, popup).unwrap());
    assert!(p.y >= b.y + b.h && p.w >= b.w.round() - 0.5, "{b:?} {p:?}");
    click_on(&mut doc, options[2]);
    run(&mut ui, &mut doc);
    assert_eq!(m.pick.peek(), 2);
    assert!(!has_class(&doc, popup, "open"));
    let text = |doc: &Document| doc.tree().get(made.value.unwrap()).unwrap().text().unwrap().to_owned();
    assert_eq!(text(&doc), "Three");
    run(&mut ui, &mut doc);
    assert_eq!(
        doc.focused(User::FIRST),
        Some(button),
        "the focus goes back to its button"
    );
    // A press outside, or Escape, closes it.
    click_on(&mut doc, button);
    run(&mut ui, &mut doc);
    click_on(&mut doc, n.status);
    run(&mut ui, &mut doc);
    assert!(!has_class(&doc, popup, "open"));
    click_on(&mut doc, button);
    run(&mut ui, &mut doc);
    key(&mut doc, Key::Escape);
    run(&mut ui, &mut doc);
    assert!(!has_class(&doc, popup, "open"));
    assert_eq!(m.pick.peek(), 2);
}

#[test]
fn long_pickers_search() {
    let (mut doc, mut ui, m, n) = live();
    let made = Made::find(&doc, n.long, &c::COMBO);
    let (button, popup) = (made.handle.unwrap(), made.body.unwrap());
    let shown = |doc: &Document| -> Vec<NodeId> {
        doc.tree()
            .children(popup)
            .skip(1)
            .filter(|&o| {
                doc.tree()
                    .element(o)
                    .is_some_and(|_| !doc.selector(o).contains("hidden"))
            })
            .filter(|&o| drawn_rect(doc, o).is_some_and(|r| r.h > 0.0))
            .collect()
    };
    click_on(&mut doc, button);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    let search = doc.tree().children(popup).next().unwrap();
    let field = Made::find(&doc, search, &c::SEARCH).body.unwrap();
    assert_eq!(doc.focused(User::FIRST), Some(field), "typing goes to the search box");
    assert_eq!(shown(&doc).len(), 12);
    doc.input(User::FIRST, Input::Text("1"));
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    // Item 1, Item 10, Item 11.
    let left = shown(&doc);
    assert_eq!(left.len(), 3);
    click_on(&mut doc, left[2]);
    run(&mut ui, &mut doc);
    assert_eq!(m.long.peek(), 11);
    assert!(!has_class(&doc, popup, "open"));
    // The search starts over.
    click_on(&mut doc, button);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert_eq!(doc.value(field), Some(""));
    assert_eq!(shown(&doc).len(), 12);
}

#[test]
fn tree_items_select_open_and_follow_the_keys() {
    let (mut doc, mut ui, m, n) = live();
    let tree = doc.tree().get(n.world).and_then(|r| r.parent()).unwrap();
    let rows = |doc: &Document| -> usize {
        doc.tree()
            .children(tree)
            .filter(|&r| {
                doc.tree()
                    .element(r)
                    .is_some_and(|_| doc.selector(r).contains("sp-titem"))
            })
            .count()
    };
    assert_eq!(rows(&doc), 4);
    let camera = n.camera.unwrap();
    assert!(has_class(&doc, n.world, "open") && has_class(&doc, camera, "leaf"));
    let icon = Made::find(&doc, camera, &c::TREE_ITEM).icon.unwrap();
    assert!(doc.tree().descendants(icon).any(|i| doc.selector(i).starts_with("svg")));
    click_on(&mut doc, camera);
    run(&mut ui, &mut doc);
    assert_eq!(m.selected.peek(), Some(2));
    assert!(has_class(&doc, camera, "on"));
    // Down moves the focus and the selection to the next row.
    key(&mut doc, Key::Down);
    run(&mut ui, &mut doc);
    assert_eq!(m.selected.peek(), Some(3));
    // Its arrow closes it, without selecting it.
    let arrow = Made::find(&doc, n.world, &c::TREE_ITEM).handle.unwrap();
    click_on(&mut doc, arrow);
    run(&mut ui, &mut doc);
    assert!(!m.world.peek());
    assert_eq!(m.selected.peek(), Some(3));
    assert_eq!(rows(&doc), 2);
    // Right opens it, and Left closes it again.
    click_on(&mut doc, n.world);
    run(&mut ui, &mut doc);
    assert_eq!(m.selected.peek(), Some(1));
    key(&mut doc, Key::Right);
    run(&mut ui, &mut doc);
    assert!(m.world.peek());
    assert_eq!(rows(&doc), 4);
    key(&mut doc, Key::Left);
    run(&mut ui, &mut doc);
    assert!(!m.world.peek());
    same(&doc.current().unwrap().display_list, &fresh(&m.get()));
}

#[test]
fn tabs_and_splitters() {
    let (mut doc, mut ui, m, n) = live();
    let stats = doc.tree().children(n.tabs).nth(1).unwrap();
    click_on(&mut doc, stats);
    run(&mut ui, &mut doc);
    assert_eq!(m.tab.peek(), 1);
    assert!(has_class(&doc, stats, "on"));
    // The bar between the panes, dragged to 450 px of 900.
    let bar = doc.tree().children(n.first).nth(1).unwrap();
    let at = center(&doc, bar);
    down(&mut doc, at, Button::Primary);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, bar, "held"));
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(450.0, at.1)));
    run(&mut ui, &mut doc);
    up(&mut doc, (450.0, at.1), Button::Primary);
    run(&mut ui, &mut doc);
    let split = drawn_rect(&doc, n.first).unwrap();
    assert!(
        (m.split.peek() - (450.0 - split.x) / split.w).abs() < 0.01,
        "{}",
        m.split.peek()
    );
    assert!(!has_class(&doc, bar, "held"));
    // The pointer off the bar, which it colors.
    hover_on(&mut doc, n.status);
    run(&mut ui, &mut doc);
    same(&doc.current().unwrap().display_list, &fresh(&m.get()));
}

#[test]
fn a_tooltip_shows_once_the_pointer_rests() {
    let (mut doc, mut ui, _, n) = live();
    hover_on(&mut doc, n.tool);
    for _ in 1..sprig_components::TOOLTIP_FRAMES {
        run(&mut ui, &mut doc);
    }
    assert!(!has_class(&doc, n.tooltip, "open"));
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, n.tooltip, "open"));
    let (t, tool) = (drawn_rect(&doc, n.tooltip).unwrap(), drawn_rect(&doc, n.tool).unwrap());
    assert!(t.y >= tool.y + tool.h, "under it: {t:?} {tool:?}");
    hover_on(&mut doc, n.status);
    run(&mut ui, &mut doc);
    assert!(!has_class(&doc, n.tooltip, "open"));
}

#[test]
fn context_menus_open_at_the_pointer() {
    let (mut doc, mut ui) = mounted();
    let root = ui.root();
    let chosen = Rc::new(Cell::new(0));
    let button = ui.button(&mut doc, root, "Thing", |_| {});
    let popup = ui.context_menu(&mut doc, root, button);
    let c = chosen.clone();
    let rename = ui.menu_item(&mut doc, popup, "Rename", "F2", move |_| c.set(c.get() + 1));
    ui.menu_item(&mut doc, popup, "Delete", "Del", |_| {});
    run(&mut ui, &mut doc);
    let (x, y) = center(&doc, button);
    down(&mut doc, (x, y), Button::Secondary);
    up(&mut doc, (x, y), Button::Secondary);
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert!(has_class(&doc, popup, "open"));
    let r = drawn_rect(&doc, popup).unwrap();
    assert_eq!((r.x, r.y), (x.round(), y.round()));
    click_on(&mut doc, rename);
    run(&mut ui, &mut doc);
    assert_eq!(chosen.get(), 1);
    assert!(!has_class(&doc, popup, "open"));
}

#[test]
fn a_log_builds_the_lines_in_view() {
    let (mut doc, mut ui) = mounted();
    let root = ui.root();
    let lines = ui.var(
        (0..100_000)
            .map(|i| (Level::Warn, format!("line {i}")))
            .collect::<Vec<_>>(),
    );
    let log = ui.log(&mut doc, root, &lines, |(level, text), out| {
        out.push_str(text);
        *level
    });
    for _ in 0..3 {
        run(&mut ui, &mut doc);
    }
    let rows: Vec<NodeId> = doc
        .tree()
        .descendants(log)
        .filter(|&n| {
            doc.tree()
                .element(n)
                .is_some_and(|_| doc.selector(n).contains("sp-logline"))
        })
        .collect();
    assert!(rows.len() < 20, "{} rows", rows.len());
    let text = |doc: &Document, n: NodeId| -> String {
        doc.tree()
            .descendants(n)
            .filter_map(|t| doc.tree().get(t)?.text())
            .collect()
    };
    // Kept at the end: the last line is in view, and stays so as lines come.
    let shown = |doc: &Document, line: &str| {
        rows.iter().any(|&r| {
            text(doc, r) == line && has_class(doc, r, "warn") && drawn_rect(doc, r).is_some_and(|r| r.y < 600.0)
        })
    };
    assert!(shown(&doc, "line 99999"));
    lines.update(|l| l.push((Level::Warn, "line 100000".to_owned())));
    run(&mut ui, &mut doc);
    run(&mut ui, &mut doc);
    assert!(shown(&doc, "line 100000"));
}

/// What a part of the tree built (its ticks and popups too) goes when it does.
#[test]
fn tool_widgets_leave_nothing_behind() {
    let (mut doc, mut ui) = mounted();
    let base = ui.counts();
    let shown = ui.var(true);
    let root = ui.root();
    let m = Rc::new(Model::new(&ui, &Tools::default()));
    let (s, mm) = (shown.clone(), m.clone());
    ui.show_if(
        &mut doc,
        root,
        move || s.get(),
        move |ui, doc, _| {
            build(ui, doc, &mm);
        },
    );
    for _ in 0..3 {
        run(&mut ui, &mut doc);
    }
    assert!(!ui.ticks.is_empty() && !ui.popups.list.is_empty());
    shown.set(false);
    run(&mut ui, &mut doc);
    let (b, h, s) = ui.counts();
    assert_eq!((b, h, s), (base.0 + 1, base.1, base.2));
    assert!(ui.ticks.is_empty() && ui.popups.list.is_empty());
    assert_eq!(doc.tree().children(root).count(), 1, "only the anchor");
}

/// The macro's tool widgets build what the calls they stand for do.
#[test]
fn the_macro_builds_tool_widgets_as_their_calls_do() {
    fn by_macro(ui: &mut Ui, doc: &mut Document, on: &Var<bool>, x: &Var<f32>, pick: &Var<usize>, tab: &Var<usize>) {
        let root = ui.root();
        let names = ["One", "Two", "Three"];
        let find = ui.var(String::new());
        ui! { ui, doc, root; [on, x, pick, tab, find]
            app() {
                menu_bar() {
                    menu("File") {
                        menu_item("Open", "Ctrl+O") => |_| {}
                        menu_check("Grid", "", on)
                    }
                }
                toolbar() {
                    tool("Snap", on.get()) => on.update(|v| *v = !*v)
                    tool_separator()
                }
                panel("Props") {
                    tabs(names, tab)
                    props() {
                        prop("Speed") { drag("", x, DragSpec::default()) }
                        prop("On") { toggle("", on) }
                    }
                    prop_group("More", on) {
                        combo("Pick", pick, names)
                        search("Find", find)
                    }
                }
                status_bar() { label("Ready") }
            }
        }
    }
    fn by_calls(ui: &mut Ui, doc: &mut Document, on: &Var<bool>, x: &Var<f32>, pick: &Var<usize>, tab: &Var<usize>) {
        let root = ui.root();
        let names = ["One", "Two", "Three"];
        let app = ui.app(doc, root);
        let bar = ui.menu_bar(doc, app);
        let file = ui.menu(doc, bar, "File");
        ui.menu_item(doc, file, "Open", "Ctrl+O", |_| {});
        ui.menu_check(doc, file, "Grid", "", on);
        let tools = ui.toolbar(doc, app);
        let (o1, o2) = (on.clone(), on.clone());
        ui.tool(doc, tools, "Snap", move || o1.get(), move |_| o2.update(|v| *v = !*v));
        ui.tool_separator(doc, tools);
        let panel = ui.panel(doc, app, "Props");
        ui.tabs(doc, panel, &names, tab);
        let props = ui.props(doc, panel);
        let p = ui.prop(doc, props, "Speed");
        ui.drag(doc, p, "", x, DragSpec::default());
        let p = ui.prop(doc, props, "On");
        ui.toggle(doc, p, "", on);
        let more = ui.prop_group(doc, panel, "More", on);
        ui.combo(doc, more, "Pick", pick, &names);
        let find = ui.var(String::new());
        ui.search(doc, more, "Find", &find);
        let status = ui.status_bar(doc, app);
        ui.label(doc, status, "Ready");
    }
    let mut lists = Vec::new();
    for macro_built in [true, false] {
        let (mut doc, mut ui) = mounted();
        let (on, x, pick, tab) = (ui.var(true), ui.var(1.5f32), ui.var(1usize), ui.var(0usize));
        if macro_built {
            by_macro(&mut ui, &mut doc, &on, &x, &pick, &tab);
        } else {
            by_calls(&mut ui, &mut doc, &on, &x, &pick, &tab);
        }
        for _ in 0..3 {
            run(&mut ui, &mut doc);
        }
        lists.push(doc.current().unwrap().display_list.clone());
    }
    same(&lists[0], &lists[1]);
}
