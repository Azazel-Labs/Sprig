use std::rc::Rc;

use sprig_document::{Button, Document, FocusFrom, Input, Pointer, User, Viewport};

use super::expr::{self, Expr};
use super::{Model, Record, Value};
use crate::Bindings;

fn viewport() -> Viewport {
    Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: false,
    }
}

const STYLE: &str = "<style>.low { color: red } .done { text-decoration: line-through }</style>";

/// The live frame is the frame a page built from nothing with `html` draws.
fn assert_fresh(doc: &mut Document, html: &str) {
    doc.update(viewport());
    let live = doc.current().expect("a frame").display_list.clone();
    let fresh = Document::from_html("model.html", &format!("{STYLE}{html}"))
        .frame(viewport())
        .display_list;
    if live != fresh {
        let mut out = String::new();
        dump(doc, doc.tree().root(), &mut out);
        let at = live.cmds.iter().zip(&fresh.cmds).position(|(a, b)| a != b);
        let cmd = |l: &sprig_document::DisplayList| at.and_then(|i| l.cmds.get(i)).map(|c| format!("{c:?}"));
        panic!(
            "the live frame isn't the fresh one (command {at:?}: {:?} vs {:?}; {} vs {} commands); the page is
{out}",
            cmd(&live),
            cmd(&fresh),
            live.cmds.len(),
            fresh.cmds.len()
        );
    }
}

fn dump(doc: &Document, node: sprig_document::NodeId, out: &mut String) {
    let tree = doc.tree();
    let n = tree.get(node).unwrap();
    if let Some(t) = n.text() {
        out.push_str(t);
        return;
    }
    let tag = n.element().map(|e| doc.atoms().name(e.tag).to_owned());
    if let Some(tag) = &tag {
        out.push('<');
        out.push_str(tag);
        for a in n.element().unwrap().attrs.iter() {
            out.push_str(&format!(" {}='{}'", doc.atoms().name(a.name), a.value.as_str()));
        }
        out.push('>');
    }
    for c in tree.children(node) {
        dump(doc, c, out);
    }
    if let Some(tag) = &tag {
        out.push_str(&format!("</{tag}>"));
    }
}

fn open(html: &str) -> Document {
    Document::from_html("model.html", &format!("{STYLE}{html}"))
}

fn bind(model: &Model, binds: &mut Bindings, doc: &mut Document) {
    let root = doc.tree().root();
    let bound = model.bind(binds, doc, root);
    assert_eq!(bound.errors, vec![], "nothing in the markup is wrong");
}

fn eval(src: &str) -> String {
    let e = expr::parse(src).unwrap_or_else(|e| panic!("`{src}`: {e}"));
    let name = |n: &str, f: Option<&str>| match (n, f) {
        ("score", None) => Value::Num(250.0),
        ("item", Some("name")) => Value::from("Ada"),
        _ => Value::from(""),
    };
    let translate = |k: &str, args: &[Value]| {
        let mut out = String::new();
        expr::fill(if k == "points" { "{0} points" } else { k }, args, &mut out);
        out
    };
    expr::eval(&e, &name, &translate).to_string()
}

#[test]
fn expressions_read_names_and_work_out_values() {
    assert_eq!(eval("1 + 2 * 3"), "7");
    assert_eq!(eval("(1 + 2) * 3"), "9");
    assert_eq!(eval("score / 100"), "2.5");
    assert_eq!(eval("'Hi ' + item.name + '!'"), "Hi Ada!");
    assert_eq!(eval("score >= 100 && score < 300"), "true");
    assert_eq!(eval("!(score > 1) || false"), "false");
    assert_eq!(eval("score > 100 ? 'high' : 'low'"), "high");
    assert_eq!(eval("-score % 7"), "-5");
    assert_eq!(eval("fixed(2 / 3, 2)"), "0.67");
    assert_eq!(eval("round(2.5)"), "3");
    assert_eq!(eval("t('points', score)"), "250 points");
    assert_eq!(eval("\"a\" == 'a'"), "true");
    assert!(matches!(expr::parse("item.name"), Ok(Expr::Name(n, Some(f))) if n == "item" && f == "name"));
    for bad in ["1 +", "(1", "'open", "f(1)", "a ? b", "1 2", "fixed(1)"] {
        assert!(expr::parse(bad).is_err(), "`{bad}` is refused");
    }
}

#[test]
fn text_classes_attributes_and_visibility_follow_the_model() {
    let mut doc = open(
        "<p>{{name}}: {{score}} points</p><div data-class-low='health < 20' data-attr-title=\"'Health ' + health\">\
         bar</div><p data-if='score >= 100'>High score!</p>",
    );
    let mut binds = Bindings::new();
    let (name, score, health) = (binds.var("Ada".to_owned()), binds.var(0u32), binds.var(100u8));
    let model = Model::new(&binds);
    model
        .value("name", &name)
        .value("score", &score)
        .value("health", &health);
    bind(&model, &mut binds, &mut doc);
    assert_fresh(
        &mut doc,
        "<p>Ada: 0 points</p><div title='Health 100'>bar</div><p hidden>High score!</p>",
    );

    score.set(120);
    health.set(12);
    assert_eq!(binds.flush(&mut doc), 4, "the bindings that read them run");
    assert_fresh(
        &mut doc,
        "<p>Ada: 120 points</p><div class=low title='Health 12'>bar</div><p>High score!</p>",
    );

    assert_eq!(binds.flush(&mut doc), 0, "a clean flush runs nothing");
}

#[derive(Clone, PartialEq)]
struct Task {
    title: &'static str,
    done: bool,
}

impl Record for Task {
    fn field(&self, name: &str) -> Option<Value> {
        match name {
            "title" => Some(self.title.into()),
            "done" => Some(self.done.into()),
            _ => None,
        }
    }
}

fn task(title: &'static str, done: bool) -> Task {
    Task { title, done }
}

#[test]
fn lists_copy_their_template_for_each_record() {
    let mut doc = open(
        "<ul><li>first</li><li data-for='task, i in tasks' data-class-done=task.done>{{i + 1}}. {{task.title}}</li>\
         <li>last</li></ul><p>{{tasks}} tasks</p>",
    );
    let mut binds = Bindings::new();
    let tasks = binds.var(vec![task("Wash", false), task("Cook", true)]);
    let model = Model::new(&binds);
    model.list("tasks", &tasks);
    bind(&model, &mut binds, &mut doc);
    assert_fresh(
        &mut doc,
        "<ul><li>first</li><li>1. Wash</li><li class=done>2. Cook</li><li>last</li></ul><p>2 tasks</p>",
    );

    tasks.update(|t| {
        t[0].done = true;
        t.push(task("Eat", false));
    });
    binds.flush(&mut doc);
    assert_fresh(
        &mut doc,
        "<ul><li>first</li><li class=done>1. Wash</li><li class=done>2. Cook</li><li>3. Eat</li><li>last</li></ul>\
         <p>3 tasks</p>",
    );

    tasks.update(|t| t.truncate(1));
    binds.flush(&mut doc);
    assert_fresh(
        &mut doc,
        "<ul><li>first</li><li class=done>1. Wash</li><li>last</li></ul><p>1 tasks</p>",
    );

    tasks.update(Vec::clear);
    binds.flush(&mut doc);
    assert_fresh(&mut doc, "<ul><li>first</li><li>last</li></ul><p>0 tasks</p>");

    tasks.update(|t| t.push(task("Rest", false)));
    binds.flush(&mut doc);
    assert_fresh(
        &mut doc,
        "<ul><li>first</li><li>1. Rest</li><li>last</li></ul><p>1 tasks</p>",
    );
}

#[test]
fn lists_next_to_each_other_keep_their_order() {
    let mut doc = open("<div><p data-for='a in xs'>x{{a}}</p><p data-for='b in ys'>y{{b}}</p></div>");
    let mut binds = Bindings::new();
    let (xs, ys) = (binds.var(Vec::<u32>::new()), binds.var(vec![1u32]));
    let model = Model::new(&binds);
    model.list("xs", &xs).list("ys", &ys);
    bind(&model, &mut binds, &mut doc);
    assert_fresh(&mut doc, "<div><p>y1</p></div>");

    xs.update(|x| x.push(1));
    binds.flush(&mut doc);
    assert_fresh(&mut doc, "<div><p>x1</p><p>y1</p></div>");

    ys.update(|y| y.push(2));
    xs.update(|x| x.push(2));
    binds.flush(&mut doc);
    assert_fresh(&mut doc, "<div><p>x1</p><p>x2</p><p>y1</p><p>y2</p></div>");

    xs.update(Vec::clear);
    binds.flush(&mut doc);
    ys.update(Vec::clear);
    xs.update(|x| x.push(3));
    binds.flush(&mut doc);
    ys.update(|y| y.push(4));
    binds.flush(&mut doc);
    assert_fresh(&mut doc, "<div><p>x3</p><p>y4</p></div>");
}

#[test]
fn controls_bind_both_ways() {
    let mut doc = open(
        "<input id=name data-value=name><input id=check type=checkbox data-checked=on>\
         <input id=level type=range data-value=level><p>{{name}} {{on}} {{level}}</p>",
    );
    doc.set_event_log(true);
    let mut binds = Bindings::new();
    let (name, on, level) = (binds.var("Ada".to_owned()), binds.var(false), binds.var(30.0f32));
    let model = Model::new(&binds);
    model.value("name", &name).value("on", &on).value("level", &level);
    bind(&model, &mut binds, &mut doc);
    let field = doc.element_by_id("name").unwrap();
    let check = doc.element_by_id("check").unwrap();
    assert_eq!(doc.value(field), Some("Ada"));
    assert_eq!(doc.value(doc.element_by_id("level").unwrap()), Some("30"));
    doc.update(viewport());

    doc.focus(User::FIRST, Some(field), FocusFrom::Script);
    doc.input(User::FIRST, Input::Text("!"));
    binds.take_events(&doc, doc.events());
    assert_eq!(name.peek(), "Ada!");

    doc.update(viewport());
    let r = doc.element_rect(check).unwrap();
    let p = Pointer::mouse(r.x + r.w / 2.0, r.y + r.h / 2.0);
    doc.input(User::FIRST, Input::PointerMove(p));
    doc.input(
        User::FIRST,
        Input::PointerDown {
            pointer: p,
            button: Button::Primary,
        },
    );
    doc.input(
        User::FIRST,
        Input::PointerUp {
            pointer: p,
            button: Button::Primary,
        },
    );
    binds.take_events(&doc, doc.events());
    assert!(on.peek(), "clicking the checkbox checks the value");
    binds.flush(&mut doc);
    assert_eq!(doc.checked(check), Some(true));

    doc.focus(User::FIRST, None, FocusFrom::Script);
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(390.0, 290.0)));
    on.set(false);
    level.set(80.0);
    binds.flush(&mut doc);
    assert_eq!(doc.checked(check), Some(false));
    assert_eq!(doc.value(doc.element_by_id("level").unwrap()), Some("80"));
    let mut page = String::new();
    dump(&doc, doc.tree().root(), &mut page);
    assert!(page.ends_with("<p>Ada! false 80</p>"), "{page}");
}

#[test]
fn text_is_translated_and_follows_the_locale() {
    let mut doc = open("<h1 data-t=title>Title</h1><p>{{t('hello', name)}}</p><p data-t=missing></p>");
    let mut binds = Bindings::new();
    let name = binds.var("Ada".to_owned());
    let french = Rc::new(std::cell::Cell::new(false));
    let model = Model::new(&binds);
    model.value("name", &name);
    let lang = french.clone();
    model.translate(move |key, out| {
        let text = match (key, lang.get()) {
            ("title", false) => "Settings",
            ("title", true) => "Réglages",
            ("hello", false) => "Hello, {0}!",
            ("hello", true) => "Bonjour, {0} !",
            _ => "",
        };
        out.push_str(text);
    });
    bind(&model, &mut binds, &mut doc);
    assert_fresh(&mut doc, "<h1>Settings</h1><p>Hello, Ada!</p><p>missing</p>");

    french.set(true);
    model.locale_changed();
    binds.flush(&mut doc);
    assert_fresh(&mut doc, "<h1>Réglages</h1><p>Bonjour, Ada !</p><p>missing</p>");
}

#[test]
fn what_cant_be_bound_is_reported_and_the_rest_is_bound() {
    let mut doc = open(
        "<p>{{nobody}}</p><p data-if='1 +'></p><p>{{score.points}}</p>\
         <ul><li data-for='a in xs'><b data-for='b in xs'></b></li></ul><p data-for='x in score'></p><p>{{score}}</p>",
    );
    let mut binds = Bindings::new();
    let (score, xs) = (binds.var(5u32), binds.var(vec![1u32]));
    let model = Model::new(&binds);
    model.value("score", &score).list("xs", &xs);
    let root = doc.tree().root();
    let bound = model.bind(&mut binds, &mut doc, root);
    let messages: Vec<&str> = bound.errors.iter().map(|e| e.message.as_str()).collect();
    assert_eq!(messages.len(), 5, "{messages:#?}");
    assert!(messages[0].contains("no value named `nobody`"));
    assert!(messages[1].contains("data-if"));
    assert!(messages[2].contains("no fields"));
    assert!(messages[3].contains("inside another"));
    assert!(messages[4].contains("isn't a list"));
    assert_fresh(
        &mut doc,
        "<p>{{nobody}}</p><p></p><p>{{score.points}}</p><ul><li><b></b></li></ul><p></p><p>5</p>",
    );
}

#[test]
fn a_select_takes_its_options_from_a_list() {
    let mut doc = open(
        "<select id=pick data-value=pick><option data-for='c in colors' data-attr-value=c>{{c}}</option></select>",
    );
    let mut binds = Bindings::new();
    let colors = binds.var(vec!["red", "green"]);
    let pick = binds.var("green".to_owned());
    let model = Model::new(&binds);
    model.list("colors", &colors).value("pick", &pick);
    bind(&model, &mut binds, &mut doc);
    doc.update(viewport());
    let select = doc.element_by_id("pick").unwrap();
    assert_eq!(doc.value(select), Some("green"));

    colors.update(|c| c.push("blue"));
    pick.set("blue".to_owned());
    binds.flush(&mut doc);
    doc.update(viewport());
    assert_eq!(doc.value(select), Some("blue"));
}
