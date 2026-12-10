//! Tests of the tool controls: what input does to each, the keys, and that every frame changed live draws as a
//! frame of the same page from scratch.

use sprig_document::{Button, Damage, Input, Pointer, User, Viewport};

use super::*;

const PAGE: &str = r#"<html><head><style>body { margin: 0 }</style></head><body><div id="ui"></div></body></html>"#;

pub(super) fn viewport() -> Viewport {
    Viewport {
        width: 900.0,
        height: 600.0,
        auto_height: false,
    }
}

pub(super) fn mounted() -> (Document, Context) {
    let mut doc = Document::from_html("tools.html", PAGE);
    let root = doc.element_by_id("ui").unwrap();
    let cx = Context::mount(&mut doc, root).unwrap();
    // Transitions run on in a page changed live and not in a fresh one: these tests compare the two.
    doc.set_stylesheet("still", ".sp-root * { transition: none }");
    (doc, cx)
}

/// Updates the page, and checks the live frame draws as one of the same page from scratch.
pub(super) fn update(doc: &mut Document) -> Damage {
    let damage = doc.update(viewport());
    let live = doc.current().unwrap().display_list.clone();
    same(&live, &doc.frame(viewport()).display_list);
    damage
}

pub(super) fn center(doc: &Document, n: NodeId) -> (f32, f32) {
    let r = doc.drawn_rect(n).unwrap();
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

pub(super) fn down(doc: &mut Document, (x, y): (f32, f32), button: Button) {
    let p = Pointer::mouse(x, y);
    doc.input(User::FIRST, Input::PointerMove(p));
    doc.input(User::FIRST, Input::PointerDown { pointer: p, button });
}

pub(super) fn up(doc: &mut Document, (x, y): (f32, f32)) {
    let p = Pointer::mouse(x, y);
    doc.input(User::FIRST, Input::PointerMove(p));
    doc.input(
        User::FIRST,
        Input::PointerUp {
            pointer: p,
            button: Button::Primary,
        },
    );
}

pub(super) fn click(doc: &mut Document, at: (f32, f32)) {
    down(doc, at, Button::Primary);
    up(doc, at);
}

pub(super) fn click_on(doc: &mut Document, n: NodeId) {
    let at = center(doc, n);
    click(doc, at);
}

pub(super) fn hover_on(doc: &mut Document, n: NodeId) {
    let at = center(doc, n);
    hover(doc, at);
}

pub(super) fn hover(doc: &mut Document, (x, y): (f32, f32)) {
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(x, y)));
}

pub(super) fn key(doc: &mut Document, key: Key) {
    doc.input(
        User::FIRST,
        Input::Nav {
            key,
            down: true,
            shift: false,
        },
    );
    doc.input(
        User::FIRST,
        Input::Nav {
            key,
            down: false,
            shift: false,
        },
    );
}

pub(super) fn has_class(doc: &Document, n: NodeId, class: &str) -> bool {
    let atom = doc.atoms().get(class);
    atom.is_some_and(|a| doc.tree().element(n).is_some_and(|e| e.has_class(a)))
}

/// The slot of widget element `n`.
pub(super) fn slot(cx: &Context, n: NodeId) -> &Slot {
    &cx.slots[cx.by_node[&n].0 as usize]
}

/// What the editor-like test UI edits.
#[derive(Clone, Debug)]
struct Tools {
    speed: f32,
    count: i32,
    pos: [f32; 3],
    on: bool,
    pick: usize,
    tab: usize,
    split: f32,
    selected: &'static str,
    grid: bool,
    news: u32,
    log: Vec<(Level, String)>,
}

impl Default for Tools {
    fn default() -> Tools {
        Tools {
            speed: 1.0,
            count: 3,
            pos: [0.0, 1.0, 2.0],
            on: false,
            pick: 0,
            tab: 0,
            split: 0.3,
            selected: "",
            grid: true,
            news: 0,
            log: (0..50).map(|i| (Level::Info, format!("line {i}"))).collect(),
        }
    }
}

/// The nodes of the widgets the tests press.
#[derive(Default, Debug)]
struct Nodes {
    file: Option<NodeId>,
    edit: Option<NodeId>,
    new: Option<NodeId>,
    speed: Option<NodeId>,
    pos: Option<NodeId>,
    combo: Option<NodeId>,
    tabs: Option<NodeId>,
    tree: Vec<(&'static str, NodeId)>,
    status: Option<NodeId>,
}

const SCENE: &[(&str, &[&str])] = &[("World", &["Camera", "Light", "Player"]), ("Sky", &[])];

fn build(ui: &mut Ui<'_>, t: &mut Tools, n: &mut Nodes) {
    ui.app(|ui| {
        ui.menu_bar(|ui| {
            ui.menu("File", |ui| {
                let r = ui.menu_item("New", "Ctrl+N");
                n.new = Some(r.node());
                if r.clicked() {
                    t.news += 1;
                }
                ui.menu_check("Grid", "", &mut t.grid);
                ui.menu("Recent", |ui| ui.menu_item("a.scene", ""));
            });
            ui.menu("Edit", |ui| ui.menu_item("Undo", "Ctrl+Z"));
            n.file = ui.cx.slots[ui.cx.stack.last().unwrap().next[0] as usize].handle;
            n.edit = ui.cx.slots[ui.cx.stack.last().unwrap().next[1] as usize].handle;
        });
        ui.toolbar(|ui| {
            ui.icon("+").tool("##add", false);
            ui.tool_separator();
            ui.tool("Play", t.on);
        });
        ui.split_h("main", &mut t.split, |ui| {
            ui.pane(|ui| {
                ui.panel("Hierarchy", |ui| {
                    ui.tree_view("scene", |ui| {
                        for &(name, kids) in SCENE {
                            ui.default_open();
                            let r = ui.tree_item(name, t.selected == name, kids.is_empty(), |ui| {
                                for &kid in kids {
                                    let r = ui.tree_item(kid, t.selected == kid, true, |_| {});
                                    if r.clicked() {
                                        t.selected = kid;
                                    }
                                    n.tree.push((kid, r.node()));
                                }
                            });
                            if r.clicked() {
                                t.selected = name;
                            }
                            n.tree.push((name, r.node()));
                        }
                    });
                })
            });
            ui.pane(|ui| {
                ui.panel("Inspector", |ui| {
                    n.tabs = Some(ui.tabs("tabs", &["Properties", "Log"], &mut t.tab).node());
                    if t.tab == 0 {
                        ui.props(|ui| {
                            ui.prop_group("Transform", |ui| {
                                n.pos = Some(
                                    ui.prop("Position", |ui| ui.vec3("##pos", &mut t.pos, DragSpec::default()))
                                        .node(),
                                );
                            });
                            n.speed = Some(
                                ui.prop("Speed", |ui| {
                                    ui.drag("##speed", &mut t.speed, DragSpec::default().decimals(2))
                                })
                                .node(),
                            );
                            ui.inspect("Count", &mut t.count);
                            ui.inspect("Enabled", &mut t.on);
                            n.combo = Some(
                                ui.prop("Mode", |ui| ui.combo("##mode", &mut t.pick, &["Lit", "Unlit", "Wire"]))
                                    .node(),
                            );
                        });
                    } else {
                        ui.log("log", &t.log, |(level, text)| (*level, text.as_str()));
                    }
                })
            });
        });
        ui.status_bar(|ui| n.status = Some(ui.text(format_args!("{} news", t.news)).node()));
    });
}

fn frame(doc: &mut Document, cx: &mut Context, t: &mut Tools) -> Nodes {
    let mut n = Nodes::default();
    cx.frame(doc, |ui| build(ui, t, &mut n));
    assert!(cx.problems().is_empty(), "{:?}", cx.problems());
    n
}

/// Checks two display lists are the same, showing where they part when they aren't.
pub(super) fn same(a: &sprig_document::DisplayList, b: &sprig_document::DisplayList) {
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
        "the lists part at command {at} of {} and {}:
{:#?}
and
{:#?}",
        a.cmds.len(),
        b.cmds.len(),
        &a.cmds[from..(at + 3).min(a.cmds.len())],
        &b.cmds[from..(at + 3).min(b.cmds.len())]
    );
}

/// Takes the pointer and the focus away, to compare with a page no one used.
fn settle(doc: &mut Document, cx: &mut Context, t: &mut Tools) {
    // A frame first, for a focus the UI moves a frame late.
    frame(doc, cx, t);
    update(doc);
    hover(doc, (-10.0, -10.0));
    doc.focus(User::FIRST, None, FocusFrom::Script);
    frame(doc, cx, t);
    update(doc);
}

/// A fresh document and context that built `t` in one frame.
fn fresh(t: &Tools) -> sprig_document::DisplayList {
    let (mut doc, mut cx) = mounted();
    let mut t = t.clone();
    frame(&mut doc, &mut cx, &mut t);
    doc.frame(viewport()).display_list
}

#[test]
fn a_tool_ui_changes_only_what_changed() {
    let (mut doc, mut cx) = mounted();
    let mut t = Tools::default();
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    same(&doc.current().unwrap().display_list, &fresh(&t));
    frame(&mut doc, &mut cx, &mut t);
    assert_eq!(update(&mut doc), Damage::None, "the same UI again changes nothing");
    // The app changing its values shows them.
    t.speed = 2.5;
    t.pos[1] = -4.0;
    t.selected = "Light";
    t.tab = 1;
    t.split = 0.5;
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    same(&doc.current().unwrap().display_list, &fresh(&t));
    t.tab = 0;
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    settle(&mut doc, &mut cx, &mut t);
    same(&doc.current().unwrap().display_list, &fresh(&t));
}

#[test]
fn drag_fields_scrub_and_type() {
    let (mut doc, mut cx) = mounted();
    let mut t = Tools::default();
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let field = cx.by_node[&n.speed.unwrap()].0;
    let (num, edit) = (
        cx.slots[field as usize].handle.unwrap(),
        cx.slots[field as usize].body.unwrap(),
    );
    let drag_node = cx.slots[field as usize].node;
    // Dragged 50 px right: 0.5 more, at 0.01 a pixel; the click it ends with doesn't open the text field.
    let at = center(&doc, num);
    down(&mut doc, at, Button::Primary);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    hover(&mut doc, (at.0 + 50.0, at.1));
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(t.speed, 1.5);
    up(&mut doc, (at.0 + 50.0, at.1));
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(!has_class(&doc, drag_node, "editing"));
    // A click without moving opens it, focused, with the value in it; Enter sets what was typed.
    click(&mut doc, at);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(has_class(&doc, drag_node, "editing"));
    assert_eq!(doc.value(edit), Some("1.50"));
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(doc.focused(User::FIRST), Some(edit));
    doc.input(User::FIRST, Input::Text("2.345"));
    key(&mut doc, Key::Enter);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(t.speed, 2.35, "rounded to its two digits");
    assert!(!has_class(&doc, drag_node, "editing"));
    // Escape drops what was typed.
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(doc.focused(User::FIRST), Some(num), "the focus goes back to the number");
    key(&mut doc, Key::Enter);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(doc.focused(User::FIRST), Some(edit), "Enter opens it too");
    doc.input(User::FIRST, Input::Text("9"));
    key(&mut doc, Key::Escape);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(t.speed, 2.35);
    assert!(!has_class(&doc, drag_node, "editing"));
    settle(&mut doc, &mut cx, &mut t);
    same(&doc.current().unwrap().display_list, &fresh(&t));
}

#[test]
fn a_vectors_fields_have_their_axes() {
    let (mut doc, mut cx) = mounted();
    let mut t = Tools::default();
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n = frame(&mut doc, &mut cx, &mut t);
    let vec = cx.by_node[&n.pos.unwrap()].0;
    let fields: Vec<u32> = cx.slots[vec as usize].children.iter().copied().collect();
    assert_eq!(fields.len(), 3);
    for (f, axis) in fields.iter().zip(["x", "y", "z"]) {
        assert!(has_class(&doc, cx.slots[*f as usize].node, axis));
        assert!(has_class(&doc, cx.slots[*f as usize].node, "nolabel"));
    }
    update(&mut doc);
    let y = cx.slots[fields[1] as usize].handle.unwrap();
    let at = center(&doc, y);
    down(&mut doc, at, Button::Primary);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    hover(&mut doc, (at.0 - 20.0, at.1));
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    up(&mut doc, (at.0 - 20.0, at.1));
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(t.pos, [0.0, 0.8, 2.0]);
}

#[test]
fn menus_open_switch_and_close() {
    let (mut doc, mut cx) = mounted();
    let mut t = Tools::default();
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let (file, edit) = (n.file.unwrap(), n.edit.unwrap());
    let menu = |doc: &Document, head: NodeId| doc.tree().get(head).unwrap().parent().unwrap();
    let open = |doc: &Document, head: NodeId| has_class(doc, menu(doc, head), "open");
    click_on(&mut doc, file);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(open(&doc, file) && !open(&doc, edit));
    // The popup is under its header.
    let popup = doc.tree().children(menu(&doc, file)).nth(1).unwrap();
    let (head, list) = (doc.drawn_rect(file).unwrap(), doc.drawn_rect(popup).unwrap());
    assert_eq!((list.x, list.y), (head.x, head.y + head.h));
    let new = n.new.unwrap();
    assert!(doc.drawn_rect(new).is_some());
    // While one is open, the pointer over another opens that one.
    hover_on(&mut doc, edit);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(open(&doc, edit) && !open(&doc, file));
    // Choosing an item closes them.
    click_on(&mut doc, file);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(open(&doc, file));
    click_on(&mut doc, n.new.unwrap());
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(t.news, 1);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(!open(&doc, file));
    // A press outside closes it, and so does Escape.
    click_on(&mut doc, file);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(open(&doc, file));
    click_on(&mut doc, n.status.unwrap());
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(!open(&doc, file));
    click_on(&mut doc, file);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(open(&doc, file));
    key(&mut doc, Key::Escape);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(!open(&doc, file));
    settle(&mut doc, &mut cx, &mut t);
    same(&doc.current().unwrap().display_list, &fresh(&t));
}

#[test]
fn submenus_open_beside_their_header() {
    let (mut doc, mut cx) = mounted();
    let mut t = Tools::default();
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    click_on(&mut doc, n.file.unwrap());
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let file = doc.tree().get(n.file.unwrap()).unwrap().parent().unwrap();
    let popup = doc.tree().children(file).nth(1).unwrap();
    let recent = doc.tree().children(popup).nth(2).unwrap();
    let head = doc.tree().children(recent).next().unwrap();
    assert!(has_class(&doc, recent, "sp-menu"));
    hover_on(&mut doc, head);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(has_class(&doc, recent, "open"));
    let sub = doc.tree().children(recent).nth(1).unwrap();
    let (h, s) = (doc.drawn_rect(head).unwrap(), doc.drawn_rect(sub).unwrap());
    assert_eq!(s.x, h.x + h.w);
    // The pointer over another item of the menu closes it.
    let grid = doc.tree().children(popup).nth(1).unwrap();
    hover_on(&mut doc, grid);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(!has_class(&doc, recent, "open"));
    // A checked item turns over.
    assert!(t.grid);
    click_on(&mut doc, grid);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(!t.grid);
}

#[test]
fn pickers_pick_and_close() {
    let (mut doc, mut cx) = mounted();
    let mut t = Tools::default();
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let combo = cx.by_node[&n.combo.unwrap()].0;
    let (node, pick, popup) = {
        let s = &cx.slots[combo as usize];
        (s.node, s.handle.unwrap(), s.body.unwrap())
    };
    click_on(&mut doc, pick);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(has_class(&doc, popup, "open"));
    let options: Vec<NodeId> = doc.tree().children(popup).collect();
    assert_eq!(options.len(), 3);
    assert!(has_class(&doc, options[0], "on"));
    click_on(&mut doc, options[2]);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(t.pick, 2);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(!has_class(&doc, popup, "open"));
    let value = cx.slots[combo as usize].value.unwrap();
    assert_eq!(doc.tree().get(value).unwrap().text(), Some("Wire"));
    assert!(doc.tree().get(node).is_some());
    settle(&mut doc, &mut cx, &mut t);
    same(&doc.current().unwrap().display_list, &fresh(&t));
}

#[test]
fn long_pickers_search() {
    let (mut doc, mut cx) = mounted();
    let names = [
        "apple",
        "apricot",
        "banana",
        "blueberry",
        "cherry",
        "date",
        "elderberry",
        "fig",
        "grape",
        "Banyan",
    ];
    let mut pick = 0;
    let run = |doc: &mut Document, cx: &mut Context, pick: &mut usize| {
        let mut node = None;
        cx.frame(doc, |ui| node = Some(ui.combo("Fruit", pick, &names).node()));
        update(doc);
        node.unwrap()
    };
    let node = run(&mut doc, &mut cx, &mut pick);
    let (handle, popup) = {
        let s = slot(&cx, node);
        (s.handle.unwrap(), s.body.unwrap())
    };
    click_on(&mut doc, handle);
    run(&mut doc, &mut cx, &mut pick);
    assert_eq!(doc.tree().children(popup).count(), 11, "a search box and the items");
    run(&mut doc, &mut cx, &mut pick);
    let search = doc.tree().children(popup).next().unwrap();
    let field = doc.tree().children(search).nth(1).unwrap();
    assert_eq!(doc.focused(User::FIRST), Some(field), "typing goes to the search box");
    doc.input(User::FIRST, Input::Text("ban"));
    run(&mut doc, &mut cx, &mut pick);
    run(&mut doc, &mut cx, &mut pick);
    let shown: Vec<NodeId> = doc.tree().children(popup).skip(1).collect();
    assert_eq!(shown.len(), 2, "banana and Banyan");
    click_on(&mut doc, shown[1]);
    run(&mut doc, &mut cx, &mut pick);
    assert_eq!(pick, 9);
}

#[test]
fn tree_items_select_open_and_follow_the_keys() {
    let (mut doc, mut cx) = mounted();
    let mut t = Tools::default();
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let node = |n: &Nodes, name: &str| n.tree.iter().find(|(k, _)| *k == name).unwrap().1;
    assert_eq!(n.tree.len(), 5, "World is open at first");
    // A click on a row selects it.
    click_on(&mut doc, node(&n, "Light"));
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(t.selected, "Light");
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert!(has_class(&doc, node(&n, "Light"), "on"));
    // The keys move the focus, and the selection follows.
    key(&mut doc, Key::Down);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(t.selected, "Player");
    assert_eq!(doc.focused(User::FIRST), Some(node(&n, "Player")));
    key(&mut doc, Key::Left);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(t.selected, "World", "Left goes to the parent");
    // Left closes an open row, Right opens it.
    key(&mut doc, Key::Left);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n2 = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(n2.tree.len(), 2);
    assert!(!has_class(&doc, node(&n, "World"), "open"));
    key(&mut doc, Key::Right);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(n.tree.len(), 5);
    // A click on a row's arrow opens or closes it, and doesn't select.
    let world = cx.slots[cx.by_node[&node(&n, "World")].0 as usize].handle.unwrap();
    click_on(&mut doc, world);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(n.tree.len(), 2);
    assert_eq!(t.selected, "World");
    // The rows are indented by depth.
    assert_eq!(
        doc.tree()
            .element(node(&n, "Sky"))
            .unwrap()
            .attr(doc.atoms().get("style").unwrap())
            .unwrap()
            .value
            .as_str(),
        "--d: 0"
    );
    // Opened again, it's the tree a fresh page shows.
    click_on(&mut doc, world);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    settle(&mut doc, &mut cx, &mut t);
    same(&doc.current().unwrap().display_list, &fresh(&t));
}

#[test]
fn tabs_and_splitters() {
    let (mut doc, mut cx) = mounted();
    let mut t = Tools::default();
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let n = frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    let tabs: Vec<NodeId> = doc.tree().children(n.tabs.unwrap()).collect();
    assert!(has_class(&doc, tabs[0], "on") && !has_class(&doc, tabs[1], "on"));
    click_on(&mut doc, tabs[1]);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(t.tab, 1);
    assert!(has_class(&doc, tabs[1], "on") && !has_class(&doc, tabs[0], "on"));
    same(&doc.current().unwrap().display_list, &fresh(&t));
    // The splitter, dragged to the middle of the view.
    let bar = cx
        .slots
        .iter()
        .position(|s| s.kind == Kind::Splitter && s.seen == cx.frame)
        .unwrap();
    let bar = cx.slots[bar].node;
    let at = center(&doc, bar);
    down(&mut doc, at, Button::Primary);
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    hover(&mut doc, (450.0, at.1));
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    up(&mut doc, (450.0, at.1));
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    assert_eq!(t.split, 0.5);
    let r = doc.drawn_rect(bar).unwrap();
    assert_eq!(r.x, 450.0);
}

#[test]
fn context_menus_open_at_the_pointer() {
    let (mut doc, mut cx) = mounted();
    let mut chosen = 0;
    let run = |doc: &mut Document, cx: &mut Context, chosen: &mut i32| {
        let mut node = None;
        cx.frame(doc, |ui| {
            let r = ui.button("Thing");
            node = Some(r.node());
            ui.context_menu(r.node(), |ui| {
                if ui.menu_item("Rename", "F2").clicked() {
                    *chosen += 1;
                }
                ui.menu_item("Delete", "Del");
            });
        });
        update(doc);
        node.unwrap()
    };
    let button = run(&mut doc, &mut cx, &mut chosen);
    let (x, y) = center(&doc, button);
    down(&mut doc, (x, y), Button::Secondary);
    run(&mut doc, &mut cx, &mut chosen);
    run(&mut doc, &mut cx, &mut chosen);
    let popup = doc.tree().node(button).next_sibling().unwrap();
    assert!(has_class(&doc, popup, "open"));
    let r = doc.drawn_rect(popup).unwrap();
    assert_eq!((r.x, r.y), (x.round(), y.round()));
    let rename = doc.tree().children(popup).next().unwrap();
    click_on(&mut doc, rename);
    run(&mut doc, &mut cx, &mut chosen);
    run(&mut doc, &mut cx, &mut chosen);
    assert_eq!(chosen, 1);
    assert!(!has_class(&doc, popup, "open"));
}

#[test]
fn a_log_builds_the_lines_in_view() {
    let (mut doc, mut cx) = mounted();
    let lines: Vec<(Level, String)> = (0..100_000).map(|i| (Level::Warn, format!("line {i}"))).collect();
    let run = |doc: &mut Document, cx: &mut Context, lines: &[(Level, String)]| {
        cx.frame(doc, |ui| {
            ui.document()
                .set_stylesheet("log", ".sp-log { height: 200px; flex: none }");
            ui.log("log", lines, |(l, s)| (*l, s.as_str()));
        });
        update(doc);
    };
    run(&mut doc, &mut cx, &lines);
    run(&mut doc, &mut cx, &lines);
    run(&mut doc, &mut cx, &lines);
    assert!(cx.len() < 30, "{} widgets", cx.len());
    // Kept at the end: the last line is in view.
    let log = cx.slots.iter().find(|s| s.kind == Kind::Log).unwrap().node;
    let last = doc
        .tree()
        .node(log)
        .last_child()
        .and_then(|n| doc.tree().node(n).prev_sibling())
        .unwrap();
    let text = doc.tree().node(last).first_child().unwrap();
    assert_eq!(doc.tree().get(text).unwrap().text(), Some("line 99999"));
    assert!(has_class(&doc, last, "warn"));
}

#[test]
fn flavors_switch_as_one_style_sheet() {
    let (mut doc, mut cx) = mounted();
    let mut t = Tools::default();
    frame(&mut doc, &mut cx, &mut t);
    update(&mut doc);
    for flavor in Flavor::ALL {
        set_flavor(&mut doc, flavor);
        frame(&mut doc, &mut cx, &mut t);
        update(&mut doc);
    }
}
