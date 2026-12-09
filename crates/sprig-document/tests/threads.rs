//! A document on one thread and its renderer on another: frame deltas keep the renderer's copy of the display
//! list, and its glyph outlines, in step, and what it draws from them is what the document's thread draws.

use std::fmt::Write;
use std::sync::mpsc;

use sprig_document::{Damage, Document, FrameDelta, Image, Mirror, User, Viewport};

const HEAD: &str = r##"<html><head><style>
    body { margin: 0; font-size: 14px; background: white }
    .card { margin: 8px; padding: 12px; background: #eee; border-radius: 6px }
    .card:hover { background: #ddf }
    .heavy { font-weight: 800 }
    .wide { padding: 30px }
    .fade { transition: background-color 1s linear }
    .list { height: 80px; overflow-y: scroll } .row { padding: 2px 8px; border-bottom: 1px solid #ccc }
    .odd { background: linear-gradient(#fff, #ccd) }
</style></head><body>
    <div class="card fade" id="a"><p id="p">Hover me</p></div>
    <div class="card" id="b">Second <b>card</b></div>
    <div class="list" id="l">"##;

/// The page: two cards, and a list of rows that slide in and out of view as it scrolls.
fn page() -> String {
    let mut html = String::from(HEAD);
    for i in 0..200 {
        let class = if i % 2 == 1 { "row odd" } else { "row" };
        _ = write!(
            html,
            r#"<div class="{class}"><span>Row {i}</span> <b>{}</b></div>"#,
            i * 37
        );
    }
    html + "</div></body></html>"
}

/// What the document's thread does, step by step: each step changes the page, then the frame is brought up to
/// date and its delta recorded.
type Step = (&'static str, Box<dyn Fn(&mut Document) + Send>);

fn steps(doc: &Document) -> Vec<Step> {
    let a = doc.element_by_id("a").unwrap();
    let b = doc.element_by_id("b").unwrap();
    let text = doc.tree().children(doc.element_by_id("p").unwrap()).next().unwrap();
    let list = doc.element_by_id("l").unwrap();
    vec![
        ("hover", Box::new(move |d| d.set_hovered(User::FIRST, Some(b)))),
        // Glyphs the renderer hasn't drawn: outlines from its own fonts.
        ("text", Box::new(move |d| _ = d.set_text(text, "Quickly jumping foxes"))),
        // A weight not used before: a font the engine adds, passed on with the delta.
        ("heavy", Box::new(move |d| _ = d.set_class(a, "heavy", true))),
        ("wide", Box::new(move |d| _ = d.set_class(b, "wide", true))),
        // A running transition: frames where only the clock moves.
        ("fade", Box::new(move |d| d.set_hovered(User::FIRST, Some(a)))),
        ("tick", Box::new(move |d| d.set_time(0.25))),
        ("tick-again", Box::new(move |d| d.set_time(0.5))),
        ("same", Box::new(|_| {})),
        // Rows that slide in at one end and out at the other: splices.
        ("scroll", Box::new(move |d| _ = d.scroll_to(list, (0.0, 300.0)))),
        ("scroll-more", Box::new(move |d| _ = d.scroll_to(list, (0.0, 520.0)))),
        ("scroll-back", Box::new(move |d| _ = d.scroll_to(list, (0.0, 140.0)))),
        ("scroll-far", Box::new(move |d| _ = d.scroll_to(list, (0.0, 2000.0)))),
    ]
}

#[test]
fn a_renderer_thread_draws_what_the_document_draws() {
    let viewport = Viewport {
        width: 300.0,
        height: 200.0,
        auto_height: true,
    };
    let scale = 1.5;
    let mut doc = Document::from_html("threads.html", &page());
    let steps = steps(&doc);
    // Two deltas go back and forth: the document records into one while the renderer applies the other.
    let (send, frames) = mpsc::sync_channel::<(&'static str, FrameDelta, Image)>(1);
    let (give_back, spare) = mpsc::channel::<FrameDelta>();
    give_back.send(FrameDelta::new()).unwrap();
    give_back.send(FrameDelta::new()).unwrap();
    std::thread::scope(|s| {
        s.spawn(move || {
            let mut kinds = Vec::new();
            for (name, change) in std::iter::once(("first", Box::new(|_: &mut Document| {}) as Box<_>)).chain(steps) {
                change(&mut doc);
                let damage = doc.update(viewport);
                kinds.push(match &damage {
                    Damage::None => 'n',
                    Damage::Paint(_) => 'p',
                    Damage::Full => 'f',
                    Damage::Splice(_) => 's',
                });
                let mut delta = spare.recv().unwrap();
                doc.record_delta(&damage, scale, &mut delta);
                doc.give_back_damage(damage);
                let frame = doc.current().unwrap().clone();
                send.send((name, delta, doc.render(&frame, scale))).unwrap();
            }
            // Every kind of frame went across.
            for k in ['n', 'p', 'f', 's'] {
                assert!(kinds.contains(&k), "{k} in {kinds:?}");
            }
        });
        s.spawn(move || {
            let mut mirror = Mirror::new();
            for (name, delta, expected) in frames {
                mirror.apply(&delta);
                let drawn = sprig_paint::cpu::render(&mirror.list, &mut mirror.glyphs);
                assert!(drawn == expected, "{name}: the renderer's thread drew something else");
                // The receiver may be gone after the last frame.
                _ = give_back.send(delta);
            }
            assert!(mirror.glyphs.fonts().len() >= 3, "the engine's fonts came across");
        });
    });
}
