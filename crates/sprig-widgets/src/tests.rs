use std::cell::Cell;
use std::rc::Rc;

use sprig_document::{Button, DisplayList, Input, Pointer, User, Viewport};

use super::*;

const PAGE: &str = r#"<html><head><style>body { margin: 0 }</style></head><body><div id="ui"></div></body></html>"#;

fn viewport() -> Viewport {
    Viewport {
        width: 800.0,
        height: 600.0,
        auto_height: false,
    }
}

fn mounted() -> (Document, Ui) {
    let mut doc = Document::from_html("widgets.html", PAGE);
    let root = doc.element_by_id("ui").unwrap();
    let ui = Ui::mount(&mut doc, root).unwrap();
    // Transitions run on in a page changed live and not in a fresh one: these tests compare the two.
    doc.set_stylesheet("still", ".sp-root .sp-box, .sp-root .sp-button { transition: none }");
    (doc, ui)
}

/// What a test UI shows.
#[derive(Clone, Debug, PartialEq)]
struct State {
    volume: f32,
    muted: bool,
    advanced: bool,
    items: Vec<(u32, &'static str)>,
    name: String,
}

impl Default for State {
    fn default() -> State {
        State {
            volume: 0.25,
            muted: false,
            advanced: false,
            items: vec![(1, "one"), (2, "two"), (3, "three")],
            name: "Ada".to_owned(),
        }
    }
}

/// The values a test UI follows.
struct Model {
    volume: Var<f32>,
    muted: Var<bool>,
    advanced: Var<bool>,
    items: Var<Vec<(u32, &'static str)>>,
    name: Var<String>,
}

impl Model {
    fn new(ui: &Ui, s: &State) -> Model {
        Model {
            volume: ui.var(s.volume),
            muted: ui.var(s.muted),
            advanced: ui.var(s.advanced),
            items: ui.var(s.items.clone()),
            name: ui.var(s.name.clone()),
        }
    }

    fn set(&self, s: &State) {
        self.volume.set(s.volume);
        self.muted.set(s.muted);
        self.advanced.set(s.advanced);
        self.items.set(s.items.clone());
        self.name.set(s.name.clone());
    }
}

/// Builds the test UI, with the macro.
fn build(ui: &mut Ui, doc: &mut Document, m: &Model) {
    let Model {
        volume,
        muted,
        advanced,
        items,
        name,
    } = m;
    let root = ui.root();
    ui! { ui, doc, root; [volume, muted, advanced, items, name]
        window("Settings") {
            slider("Volume", volume, 0.0..=1.0)
            checkbox("Muted", muted)
            text("{:.0}%", volume.get() * 100.0)
            progress(volume.get())
            field("Name", name)
            if !muted.get() {
                p.hint(title = name.get()) { "Sound is on" }
            }
            collapse("Advanced", advanced) {
                label("Deep settings")
            }
            for item in items by item.0 {
                row() {
                    text("{} {}", item.get().0, item.get().1)
                    if item.get().0 % 2 == 0 {
                        span.even { "even" }
                    }
                }
            }
        }
    }
}

/// A fresh document and UI built with `s` in one go: what an incremental one has to draw too.
fn fresh(s: &State) -> DisplayList {
    let (mut doc, mut ui) = mounted();
    let m = Model::new(&ui, s);
    build(&mut ui, &mut doc, &m);
    ui.update(&mut doc);
    doc.frame(viewport()).display_list
}

#[test]
fn changes_draw_what_a_fresh_build_draws() {
    let (mut doc, mut ui) = mounted();
    let mut s = State::default();
    let m = Model::new(&ui, &s);
    build(&mut ui, &mut doc, &m);
    ui.update(&mut doc);
    doc.update(viewport());
    assert_eq!(doc.current().unwrap().display_list, fresh(&s));
    let steps: [fn(&mut State); 7] = [
        |s| s.volume = 0.8,
        |s| s.muted = true,
        |s| s.advanced = true,
        |s| s.items = vec![(3, "three"), (1, "one"), (2, "two")],
        |s| s.items = vec![(4, "four"), (1, "uno"), (2, "two"), (5, "five")],
        |s| s.items.clear(),
        |s| {
            s.muted = false;
            s.name = "Bo".to_owned();
            s.items = vec![(2, "two"), (6, "six")];
        },
    ];
    for step in steps {
        step(&mut s);
        m.set(&s);
        ui.update(&mut doc);
        doc.update(viewport());
        assert_eq!(doc.current().unwrap().display_list, fresh(&s), "{s:?}");
    }
}

#[test]
fn a_frame_with_nothing_written_runs_nothing() {
    let (mut doc, mut ui) = mounted();
    let m = Model::new(&ui, &State::default());
    build(&mut ui, &mut doc, &m);
    ui.update(&mut doc);
    doc.update(viewport());
    assert_eq!(ui.update(&mut doc), 0);
    assert_eq!(doc.update(viewport()), sprig_document::Damage::None);
    // One value written: only what reads it runs.
    m.volume.set(0.5);
    let ran = ui.update(&mut doc);
    assert!((1..=4).contains(&ran), "{ran}");
}

#[test]
fn reordered_rows_keep_their_elements() {
    let (mut doc, mut ui) = mounted();
    let root = ui.root();
    let items = ui.var(vec![1u32, 2, 3]);
    ui.each(
        &mut doc,
        root,
        &items,
        |i| *i,
        |ui, doc, parent, item| {
            ui.text(doc, parent, move || item.get());
        },
    );
    let texts = |doc: &Document| -> Vec<(NodeId, String)> {
        doc.tree()
            .children(root)
            .filter(|&n| {
                doc.tree()
                    .element(n)
                    .is_some_and(|_| doc.selector(n).contains("sp-text"))
            })
            .map(|n| {
                (
                    n,
                    doc.tree()
                        .children(n)
                        .next()
                        .and_then(|t| doc.tree().get(t)?.text().map(str::to_owned))
                        .unwrap(),
                )
            })
            .collect()
    };
    let before = texts(&doc);
    assert_eq!(
        before.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(),
        ["1", "2", "3"]
    );
    items.set(vec![3, 1, 2]);
    ui.update(&mut doc);
    let after = texts(&doc);
    assert_eq!(
        after.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(),
        ["3", "1", "2"]
    );
    assert_eq!(after[0].0, before[2].0, "row 3 moved, not rebuilt");
    assert_eq!(after[1].0, before[0].0);
    // The hidden anchor stays last.
    let last = doc.tree().children(root).last().unwrap();
    assert!(
        doc.tree()
            .element(last)
            .is_some_and(|_| doc.selector(last).starts_with("i"))
    );
}

#[test]
fn what_goes_leaves_nothing_behind() {
    let (mut doc, mut ui) = mounted();
    let base = ui.counts();
    let m = Model::new(&ui, &State::default());
    let shown = ui.var(true);
    let root = ui.root();
    let inner = Model {
        volume: m.volume.clone(),
        muted: m.muted.clone(),
        advanced: m.advanced.clone(),
        items: m.items.clone(),
        name: m.name.clone(),
    };
    let s = shown.clone();
    ui.show_if(
        &mut doc,
        root,
        move || s.get(),
        move |ui, doc, _| build(ui, doc, &inner),
    );
    ui.update(&mut doc);
    let built = ui.counts();
    assert!(
        built.0 > base.0 + 10 && built.1 > base.1 && built.2 > base.2 + 3,
        "{built:?}"
    );
    // Rows go with the list: two of three, and the one row's own parts.
    m.items.set(vec![(7, "seven")]);
    ui.update(&mut doc);
    let one_row = ui.counts();
    assert!(one_row.0 < built.0 && one_row.2 < built.2, "{one_row:?} {built:?}");
    shown.set(false);
    ui.update(&mut doc);
    // The show_if's own watch and scope stay, nothing of what it built.
    let (b, h, s) = ui.counts();
    assert_eq!((b, h, s), (base.0 + 1, base.1, base.2));
    assert_eq!(doc.tree().children(root).count(), 1, "only the anchor");
    shown.set(true);
    ui.update(&mut doc);
    assert_eq!(ui.counts(), one_row);
}

#[test]
fn events_bubble_until_handled() {
    let (mut doc, mut ui) = mounted();
    let root = ui.root();
    let clicks = Rc::new(Cell::new(0));
    let seen = Rc::new(Cell::new(0));
    let body = ui.window(&mut doc, root, "Events");
    let c = clicks.clone();
    let button = ui.button(&mut doc, body, "Go", move |_| c.set(c.get() + 1));
    let label = ui.label(&mut doc, body, "Text");
    let s = seen.clone();
    ui.on(body, move |_, _| {
        s.set(s.get() + 1);
        Reply::Unhandled
    });
    let ev = |node, kind| Event {
        user: User::FIRST,
        node,
        kind,
    };
    assert!(ui.dispatch(&mut doc, &ev(button, EventKind::Activated)));
    assert_eq!((clicks.get(), seen.get()), (1, 0), "the button handled it");
    assert!(!ui.dispatch(&mut doc, &ev(label, EventKind::Activated)));
    assert_eq!((clicks.get(), seen.get()), (1, 1), "it came up to the body");
    assert!(!ui.dispatch(&mut doc, &ev(button, EventKind::Focused)));
    assert_eq!((clicks.get(), seen.get()), (1, 2), "the button passed it up");
}

#[test]
fn clicks_and_drags_reach_their_widgets() {
    let (mut doc, mut ui) = mounted();
    let root = ui.root();
    let (volume, muted) = (ui.var(0.0f32), ui.var(false));
    let clicks = Rc::new(Cell::new(0));
    let body = ui.window(&mut doc, root, "Stats");
    let c = clicks.clone();
    let go = ui.button(&mut doc, body, "Go", move |_| c.set(c.get() + 1));
    let check = ui.checkbox(&mut doc, body, "Muted", &muted);
    let slider = ui.slider(&mut doc, body, "Volume", &volume, 0.0..=10.0);
    ui.update(&mut doc);
    doc.update(viewport());
    let center = |doc: &Document, n: NodeId| {
        let r = doc.drawn_rect(n).unwrap();
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    let click = |doc: &mut Document, (x, y): (f32, f32)| {
        let p = Pointer::mouse(x, y);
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
    };
    let (g, k) = (center(&doc, go), center(&doc, check));
    click(&mut doc, g);
    click(&mut doc, k);
    let track = sprig_components::part(&doc, slider, sprig_components::SLIDER.parts.handle.unwrap()).unwrap();
    let r = doc.drawn_rect(track).unwrap();
    click(&mut doc, (r.x + r.w * 0.75, r.y + r.h / 2.0));
    ui.update(&mut doc);
    assert_eq!(clicks.get(), 1);
    assert!(muted.peek());
    assert!((volume.peek() - 7.5).abs() < 0.01, "{}", volume.peek());
    assert!(
        doc.tree()
            .get(check)
            .is_some_and(|_| doc.selector(check).contains("on"))
    );
    // Taken once.
    ui.update(&mut doc);
    assert_eq!(clicks.get(), 1);
    assert!(muted.peek());
}

#[test]
fn a_window_drags_by_its_title() {
    let (mut doc, mut ui) = mounted();
    let root = ui.root();
    let body = ui.window(&mut doc, root, "Drag me");
    ui.update(&mut doc);
    doc.update(viewport());
    let window = doc.tree().get(body).unwrap().parent().unwrap();
    let before = doc.translate(window).unwrap();
    assert_eq!(before, (20.0, 20.0), "the first window's place");
    let title = doc.tree().children(window).next().unwrap();
    let t = doc.drawn_rect(title).unwrap();
    let (x, y) = (t.x + 10.0, t.y + t.h / 2.0);
    doc.input(
        User::FIRST,
        Input::PointerDown {
            pointer: Pointer::mouse(x, y),
            button: Button::Primary,
        },
    );
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(x + 50.0, y + 20.0)));
    ui.update(&mut doc);
    assert_eq!(doc.translate(window), Some((before.0 + 50.0, before.1 + 20.0)));
    doc.input(
        User::FIRST,
        Input::PointerUp {
            pointer: Pointer::mouse(x + 50.0, y + 20.0),
            button: Button::Primary,
        },
    );
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(x + 90.0, y + 90.0)));
    ui.update(&mut doc);
    assert_eq!(
        doc.translate(window),
        Some((before.0 + 50.0, before.1 + 20.0)),
        "let go"
    );
}

#[test]
fn typing_writes_the_field_value() {
    let (mut doc, mut ui) = mounted();
    let root = ui.root();
    let name = ui.var("Ada".to_owned());
    let field = ui.field(&mut doc, root, "Name", &name);
    let input = sprig_components::part(&doc, field, &[0]).unwrap();
    ui.update(&mut doc);
    doc.focus(User::FIRST, Some(input), FocusFrom::Script);
    doc.input(User::FIRST, Input::Text("!"));
    ui.update(&mut doc);
    assert_eq!(name.peek(), "Ada!");
}

/// Hints given before a field go to that field alone.
#[test]
fn fields_take_keyboard_hints() {
    use sprig_document::{Capitalize, EnterKey, InputMode, TextInputHints};
    let (mut doc, mut ui) = mounted();
    let root = ui.root();
    let (name, code) = (ui.var(String::new()), ui.var(String::new()));
    let hints = TextInputHints {
        mode: InputMode::Email,
        enter: EnterKey::Next,
        capitalize: Capitalize::None,
        ..TextInputHints::default()
    };
    ui.input_hints(hints);
    let mail = ui.field(&mut doc, root, "Email", &name);
    let plain = ui.field(&mut doc, root, "Code", &code);
    ui.update(&mut doc);
    let input = |doc: &Document, field| sprig_components::part(doc, field, &[0]).unwrap();
    assert_eq!(doc.input_hints_of(input(&doc, mail)), Some(hints));
    assert_eq!(doc.input_hints_of(input(&doc, plain)), Some(TextInputHints::default()));
}

#[test]
fn macro_elements_and_handlers() {
    let (mut doc, mut ui) = mounted();
    let root = ui.root();
    let hp = ui.var(50u32);
    let hits = Rc::new(Cell::new(0u32));
    ui! { &mut ui, &mut doc, root; [hp, hits]
        bar @ div.card.wide(id = "hp", data-max = "100", aria-label = format!("{} hp", hp.get()), class:low = hp.get() < 20) {
            "HP "
            span { text("{}", hp.get()) }
        } => hits.set(hits.get() + 1)
        button("Hit") => |_doc| hp.update(|h| *h = h.saturating_sub(40))
        label(format!("bar is {bar:?}"))
        button.plain(id = "plain") { "Plain" }
    }
    ui.update(&mut doc);
    let bar = doc.element_by_id("hp").unwrap();
    let attr = |doc: &Document, name: &str| {
        let e = doc.tree().element(bar)?;
        Some(e.attr(doc.atoms().get(name)?)?.value.to_string())
    };
    assert_eq!(attr(&doc, "class").as_deref(), Some("card wide"));
    assert_eq!(attr(&doc, "data-max").as_deref(), Some("100"));
    assert_eq!(attr(&doc, "aria-label").as_deref(), Some("50 hp"));
    let button = doc
        .tree()
        .children(root)
        .find(|&n| doc.selector(n).contains("sp-button"))
        .unwrap();
    let ev = |node| Event {
        user: User::FIRST,
        node,
        kind: EventKind::Activated,
    };
    ui.dispatch(&mut doc, &ev(button));
    ui.flush(&mut doc);
    assert_eq!(attr(&doc, "aria-label").as_deref(), Some("10 hp"));
    assert_eq!(attr(&doc, "class").as_deref(), Some("card wide low"));
    ui.dispatch(&mut doc, &ev(bar));
    assert_eq!(hits.get(), 1);
    // With a class, a widget's name is the plain element.
    let plain = doc.element_by_id("plain").unwrap();
    assert_eq!(doc.selector(plain), "button#plain.plain");
}

/// With no markup at all, the UI is the whole page: its body, filling the view in the theme's colors, styled
/// further by a sheet the app hands the page from Rust.
#[test]
fn a_ui_needs_no_markup() {
    let mut doc = Document::new();
    let mut ui = Ui::new(&mut doc);
    assert_eq!(Some(ui.root()), doc.body());
    doc.set_stylesheet("app.css", ".big { font-size: 30px }");
    let count = ui.var(0u32);
    let win = ui.window(&mut doc, ui.root(), "Counter");
    let c = count.clone();
    ui.text(&mut doc, win, move || format!("{} clicks", c.get()));
    ui.update(&mut doc);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let rect = doc.element_rect(ui.root()).unwrap();
    assert_eq!((rect.w, rect.h), (800.0, 600.0));
    count.set(3);
    ui.update(&mut doc);
    doc.update(viewport());
    let live = doc.current().unwrap().display_list.clone();
    assert_eq!(live, doc.frame(viewport()).display_list);
    let text: String = doc
        .tree()
        .descendants(win)
        .filter_map(|n| doc.tree().get(n)?.text())
        .collect();
    assert!(text.contains("3 clicks"), "{text}");
}

/// `ui!` writes elements that hold nothing without an end tag, so the page has nothing to warn about.
#[test]
fn void_elements_have_no_end_tag() {
    let (mut doc, mut ui) = mounted();
    let root = ui.root();
    let src = ui.var(String::from("a.png"));
    ui! { &mut ui, &mut doc, root; [src]
        img.pic(src = src.get())
        input.field(type = "text")
    };
    ui.update(&mut doc);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let tags: Vec<_> = doc.tree().children(root).map(|n| doc.selector(n)).collect();
    assert_eq!(tags, ["img.pic", "input.field"]);
}

/// `css!` puts the sheet's text back as it was written: tokens that touched still touch, the rest are a space or
/// a line apart, comments are gone, and `0.5 em` and `# "..."` are what Rust can't read written apart.
#[test]
fn css_reads_back_the_sheet_as_written() {
    let sheet = css! {
        // A comment, gone.
        body.sp-root > .a:hover, .b .c:first-child { --sp-accent: # "3ecf8e"; margin: -4px 0.5 em calc(100% - 2px) }
        /* Another. */
        .d:nth-child(2n+1) { font-family: "Inter", sans-serif; color: #ffd166; transition: opacity 0.3s }
    };
    assert_eq!(
        sheet,
        "body.sp-root > .a:hover, .b .c:first-child { --sp-accent: #3ecf8e; margin: -4px 0.5em calc(100% - 2px) }\n\
         .d:nth-child(2n+1) { font-family: \"Inter\", sans-serif; color: #ffd166; transition: opacity 0.3s }"
    );
    // One string is the sheet as it is.
    assert_eq!(
        css!(".a { margin: 2em }\n.b { color: #1ec }"),
        ".a { margin: 2em }\n.b { color: #1ec }"
    );
    let mut doc = Document::from_html("t", r#"<html><body><p class="d">x</p></body></html>"#);
    doc.set_stylesheet("t.css", sheet);
    doc.update(viewport());
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
}

#[test]
fn multiline_macro_binds_both_ways_and_matches_fresh_frames() {
    use sprig_document::KeyEvent;
    let (mut doc, mut ui) = mounted();
    let root = ui.root();
    let notes = ui.var("first\nsecond".to_owned());
    ui! { &mut ui, &mut doc, root; [notes]
        textarea("Notes", notes)
    }
    let field = doc.tree().children(root).next().unwrap();
    let area = sprig_components::part(&doc, field, &[0]).unwrap();
    ui.update(&mut doc);
    doc.update(viewport());
    assert_eq!(doc.atoms().name(doc.tree().element(area).unwrap().tag), "textarea");
    assert_eq!(doc.value(area), Some("first\nsecond"));
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    doc.focus(User::FIRST, Some(area), FocusFrom::Script);
    doc.input(User::FIRST, Input::Key(KeyEvent::down("Enter", "Enter")));
    doc.input(User::FIRST, Input::Text("third"));
    ui.update(&mut doc);
    assert_eq!(notes.peek(), "first\nsecond\nthird");
    doc.update(viewport());
    let live = doc.current().unwrap().display_list.clone();
    assert_eq!(live, doc.frame(viewport()).display_list);
    ui.update(&mut doc);
    assert_eq!(doc.update(viewport()), sprig_document::Damage::None);
    notes.set("host\nreplacement".into());
    ui.update(&mut doc);
    assert_eq!(doc.value(area), Some("host\nreplacement"));
    doc.update(viewport());
    let live = doc.current().unwrap().display_list.clone();
    assert_eq!(live, doc.frame(viewport()).display_list);
}
