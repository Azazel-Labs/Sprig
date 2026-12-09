use std::cell::Cell;
use std::rc::Rc;

use sprig_document::{Damage, Document, FocusFrom, Input, User, Viewport};

use crate::Bindings;

fn viewport() -> Viewport {
    Viewport {
        width: 400.0,
        height: 300.0,
        auto_height: false,
    }
}

const PAGE: &str = "<style>.low { color: red }</style><p id=score>0</p><p id=name></p><div id=bar></div>";

fn page() -> Document {
    Document::from_html("bind.html", PAGE)
}

/// The live frame is the frame a page built from nothing with the same markup draws.
fn assert_fresh(doc: &mut Document, html: &str) {
    let live = doc.current().expect("a frame").display_list.clone();
    let fresh = Document::from_html("bind.html", html).frame(viewport()).display_list;
    assert_eq!(live, fresh);
}

#[test]
fn a_binding_runs_when_what_it_read_changes() {
    let mut doc = page();
    let p = doc.element_by_id("score").unwrap();
    let mut binds = Bindings::new();
    let score = binds.var(0u32);
    let runs = Rc::new(Cell::new(0));
    let counted = runs.clone();
    binds.text(
        &mut doc,
        p,
        bind!(score => {
            counted.set(counted.get() + 1);
            format!("Score: {}", score.get())
        }),
    );
    assert_eq!(runs.get(), 1, "run once as it's made");
    doc.update(viewport());

    score.set(5);
    score.set(7);
    assert!(binds.is_dirty());
    assert_eq!(binds.flush(&mut doc), 1, "run once however many writes");
    assert_eq!(runs.get(), 2);
    doc.update(viewport());
    assert_fresh(
        &mut doc,
        "<style>.low { color: red }</style><p id=score>Score: 7</p><p id=name></p><div id=bar></div>",
    );
}

#[test]
fn a_clean_flush_runs_nothing_and_changes_nothing() {
    let mut doc = page();
    let p = doc.element_by_id("score").unwrap();
    let mut binds = Bindings::new();
    let score = binds.var(3u32);
    binds.text(&mut doc, p, bind!(score => score.get()));
    doc.update(viewport());
    assert_eq!(binds.flush(&mut doc), 0);
    score.set(3);
    assert_eq!(binds.flush(&mut doc), 0, "setting the same value marks nothing");
    assert!(matches!(doc.update(viewport()), Damage::None));
}

#[test]
fn classes_and_attributes_follow_their_values() {
    let mut doc = page();
    let bar = doc.element_by_id("bar").unwrap();
    let mut binds = Bindings::new();
    let health = binds.var(100u8);
    binds.class(&mut doc, bar, "low", bind!(health => health.get() < 20));
    binds.attr(
        &mut doc,
        bar,
        "title",
        bind!(health => (health.get() < 50).then(|| health.get())),
    );
    doc.update(viewport());
    assert_fresh(&mut doc, PAGE);

    health.set(10);
    binds.flush(&mut doc);
    doc.update(viewport());
    assert_fresh(
        &mut doc,
        r#"<style>.low { color: red }</style><p id=score>0</p><p id=name></p><div id=bar class="low" title="10"></div>"#,
    );

    health.set(90);
    binds.flush(&mut doc);
    doc.update(viewport());
    assert_fresh(
        &mut doc,
        r#"<style>.low { color: red }</style><p id=score>0</p><p id=name></p><div id=bar class=""></div>"#,
    );
}

#[test]
fn a_binding_follows_what_it_read_last_time() {
    let mut doc = page();
    let p = doc.element_by_id("name").unwrap();
    let mut binds = Bindings::new();
    let (nick, full, use_nick) = (
        binds.var("Ace".to_owned()),
        binds.var("Ada".to_owned()),
        binds.var(true),
    );
    binds.text(
        &mut doc,
        p,
        bind!(nick, full, use_nick => if use_nick.get() { nick.get() } else { full.get() }),
    );
    full.set("Ada L.".to_owned());
    assert_eq!(binds.flush(&mut doc), 0, "not read while the nickname shows");
    use_nick.set(false);
    assert_eq!(binds.flush(&mut doc), 1);
    nick.set("Bee".to_owned());
    assert_eq!(binds.flush(&mut doc), 0, "no longer read");
    full.set("Ada K.".to_owned());
    assert_eq!(binds.flush(&mut doc), 1);
    doc.update(viewport());
    assert_fresh(
        &mut doc,
        "<style>.low { color: red }</style><p id=score>0</p><p id=name>Ada K.</p><div id=bar></div>",
    );
}

#[test]
fn removed_bindings_stop() {
    let mut doc = page();
    let p = doc.element_by_id("score").unwrap();
    let mut binds = Bindings::new();
    let score = binds.var(1u32);
    let b = binds.text(&mut doc, p, bind!(score => score.get()));
    score.set(2);
    binds.remove(b);
    assert!(binds.is_empty());
    assert_eq!(binds.flush(&mut doc), 0);
    // Its slot is reused by the next.
    let again = binds.text(&mut doc, p, bind!(score => score.get() * 10));
    assert_eq!(again, b);
    score.set(4);
    assert_eq!(binds.flush(&mut doc), 1);
    doc.update(viewport());
    assert_fresh(
        &mut doc,
        "<style>.low { color: red }</style><p id=score>40</p><p id=name></p><div id=bar></div>",
    );
}

#[test]
fn bindings_that_write_values_settle_in_one_flush() {
    let mut doc = page();
    let p = doc.element_by_id("score").unwrap();
    let mut binds = Bindings::new();
    let (score, doubled) = (binds.var(1u32), binds.var(0u32));
    binds.effect(&mut doc, bind!(score, doubled => |_doc| doubled.set(score.get() * 2)));
    binds.text(&mut doc, p, bind!(doubled => doubled.get()));
    score.set(21);
    assert_eq!(binds.flush(&mut doc), 2);
    doc.update(viewport());
    assert_fresh(
        &mut doc,
        "<style>.low { color: red }</style><p id=score>42</p><p id=name></p><div id=bar></div>",
    );
}

#[test]
fn a_binding_that_marks_itself_waits_for_the_next_flush() {
    let mut doc = page();
    let mut binds = Bindings::new();
    let n = binds.var(0u32);
    binds.effect(&mut doc, bind!(n => |_doc| n.update(|v| *v += 1)));
    assert!(binds.flush(&mut doc) <= super::ROUNDS);
}

#[test]
fn an_element_with_no_text_gets_some() {
    let mut doc = Document::from_html("bind.html", "<p id=empty></p>");
    let p = doc.element_by_id("empty").unwrap();
    let mut binds = Bindings::new();
    let word = binds.var("hello");
    binds.text(&mut doc, p, bind!(word => word.get()));
    doc.update(viewport());
    let live = doc.current().unwrap().display_list.clone();
    assert_eq!(
        live,
        Document::from_html("bind.html", "<p id=empty>hello</p>")
            .frame(viewport())
            .display_list
    );
}

#[test]
fn text_fields_bind_both_ways() {
    let mut doc = Document::from_html("bind.html", "<input id=name><p id=echo></p>");
    doc.set_event_log(true);
    let (field, echo) = (doc.element_by_id("name").unwrap(), doc.element_by_id("echo").unwrap());
    let mut binds = Bindings::new();
    let name = binds.var("Ada".to_owned());
    binds.input(&mut doc, field, &name);
    binds.text(&mut doc, echo, bind!(name => format!("Hi {}", name.get())));
    assert_eq!(doc.value(field), Some("Ada"));
    doc.update(viewport());

    doc.focus(User::FIRST, Some(field), FocusFrom::Script);
    doc.input(User::FIRST, Input::Text("!"));
    let mut events = Vec::new();
    doc.drain_events(&mut events);
    binds.take_events(&doc, &events);
    assert_eq!(name.peek(), "Ada!");
    binds.flush(&mut doc);
    assert_eq!(doc.value(field), Some("Ada!"));

    name.set("Bo".to_owned());
    binds.flush(&mut doc);
    assert_eq!(doc.value(field), Some("Bo"));
}

/// A removed two-way binding writes nothing more: what's typed stays in the field.
#[test]
fn removed_text_fields_write_nothing() {
    let mut doc = Document::from_html("bind.html", "<input id=name>");
    doc.set_event_log(true);
    let field = doc.element_by_id("name").unwrap();
    let mut binds = Bindings::new();
    let name = binds.var("Ada".to_owned());
    let b = binds.input(&mut doc, field, &name);
    doc.update(viewport());
    binds.remove(b);
    assert!(binds.is_empty());

    doc.focus(User::FIRST, Some(field), FocusFrom::Script);
    doc.input(User::FIRST, Input::Text("!"));
    let mut events = Vec::new();
    doc.drain_events(&mut events);
    binds.take_events(&doc, &events);
    assert_eq!(name.peek(), "Ada");
    assert_eq!(doc.value(field), Some("Ada!"));
}

#[test]
fn dropped_values_free_their_slots() {
    let binds = Bindings::new();
    let a = binds.var(1);
    let first = a.0.id;
    drop(a);
    let b = binds.var(2);
    assert_eq!(b.0.id, first);
    assert_eq!(b.version(), 0);
    b.update(|v| *v += 1);
    assert_eq!(b.version(), 1);
}
