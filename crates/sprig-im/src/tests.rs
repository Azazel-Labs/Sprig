use sprig_document::{Button, Damage, Input, Pointer, User, Viewport};

use super::*;

const PAGE: &str = r#"<html><head><style>body { margin: 0 }</style></head><body><div id="ui"></div></body></html>"#;

fn viewport() -> Viewport {
    Viewport {
        width: 800.0,
        height: 600.0,
        auto_height: false,
    }
}

fn mounted() -> (Document, Context) {
    let mut doc = Document::from_html("im.html", PAGE);
    let root = doc.element_by_id("ui").unwrap();
    let cx = Context::mount(&mut doc, root).unwrap();
    // Transitions run on in a page changed live and not in a fresh one: these tests compare the two.
    doc.set_stylesheet("still", ".sp-root .sp-box, .sp-root .sp-button { transition: none }");
    (doc, cx)
}

/// What a test UI shows.
#[derive(Clone, Debug)]
struct State {
    fps: u32,
    items: Vec<&'static str>,
    advanced: bool,
    volume: f32,
    vsync: bool,
    name: String,
    mode: u8,
    history: Vec<f32>,
    gap: f32,
}

impl Default for State {
    fn default() -> State {
        State {
            fps: 60,
            items: vec!["apple", "banana", "cherry"],
            advanced: false,
            volume: 0.5,
            vsync: true,
            name: "player".into(),
            mode: 0,
            history: vec![1.0, 3.0, 2.0, 5.0],
            gap: 4.0,
        }
    }
}

fn build(ui: &mut Ui<'_>, s: &mut State) {
    ui.window("Stats", |ui| {
        ui.text(format_args!("{} fps", s.fps));
        ui.group(|ui| {
            ui.progress(s.volume);
            ui.plot_lines("frame ms", &s.history);
        });
        ui.space(s.gap);
        ui.separator();
        for item in &s.items {
            ui.scope(item, |ui| {
                ui.row(|ui| {
                    ui.text(item);
                    ui.button("Remove");
                });
            });
        }
    });
    ui.window("Settings", |ui| {
        ui.checkbox("Vsync", &mut s.vsync);
        ui.slider("Volume", &mut s.volume, 0.0..=1.0);
        ui.input_text("Name", &mut s.name);
        ui.grid(3, |ui| {
            ui.radio("Low", &mut s.mode, 0);
            ui.radio("Mid", &mut s.mode, 1);
            ui.radio("High", &mut s.mode, 2);
        });
        if s.advanced {
            ui.collapsing("Advanced", |ui| ui.text("deep"));
            ui.class("danger").button("Reset##advanced");
        }
    });
}

/// A fresh document and context that built `state` in one frame: what an incremental one has to draw too.
fn fresh(state: &State) -> sprig_document::DisplayList {
    let (mut doc, mut cx) = mounted();
    let mut s = state.clone();
    cx.frame(&mut doc, |ui| build(ui, &mut s));
    doc.frame(viewport()).display_list
}

fn step(doc: &mut Document, cx: &mut Context, s: &mut State) -> Damage {
    cx.frame(doc, |ui| build(ui, s));
    assert!(cx.problems().is_empty(), "{:?}", cx.problems());
    let damage = doc.update(viewport());
    assert_eq!(doc.current().unwrap().display_list, fresh(s), "{s:?}");
    damage
}

#[test]
fn frames_change_only_what_changed() {
    let (mut doc, mut cx) = mounted();
    let mut s = State::default();
    step(&mut doc, &mut cx, &mut s);
    let widgets = cx.len();
    // The same UI again changes nothing.
    assert_eq!(step(&mut doc, &mut cx, &mut s), Damage::None);
    assert_eq!(cx.len(), widgets);
    // A label is repainted, not laid out again.
    s.fps = 61;
    let damage = step(&mut doc, &mut cx, &mut s);
    assert!(matches!(damage, Damage::Paint(_)), "{damage:?}");
    // So is a slider's and a progress bar's amount.
    s.volume = 0.75;
    let damage = step(&mut doc, &mut cx, &mut s);
    assert!(matches!(damage, Damage::Paint(_)), "{damage:?}");
    s.history.push(4.0);
    step(&mut doc, &mut cx, &mut s);
    s.vsync = false;
    s.mode = 2;
    s.name = "someone".into();
    step(&mut doc, &mut cx, &mut s);
    assert_eq!(cx.len(), widgets);
}

#[test]
fn space_and_groups_follow_the_code() {
    let (mut doc, mut cx) = mounted();
    let mut s = State::default();
    step(&mut doc, &mut cx, &mut s);
    let space = doc
        .tree()
        .descendants(doc.tree().root())
        .find(|&n| doc.selector(n).contains("sp-space"))
        .unwrap();
    let before = doc.element_rect(space).unwrap();
    s.gap = 30.0;
    step(&mut doc, &mut cx, &mut s);
    assert_eq!(doc.element_rect(space).unwrap().h - before.h, 26.0);
    // The same height again sets nothing.
    assert_eq!(step(&mut doc, &mut cx, &mut s), Damage::None);
    s.gap = -5.0;
    step(&mut doc, &mut cx, &mut s);
    assert_eq!(doc.element_rect(space).unwrap().h, 0.0);
}

#[test]
fn structure_follows_the_code() {
    let (mut doc, mut cx) = mounted();
    let mut s = State::default();
    step(&mut doc, &mut cx, &mut s);
    let widgets = cx.len();
    // Appearing, with a class of the page's.
    s.advanced = true;
    step(&mut doc, &mut cx, &mut s);
    assert_eq!(cx.len(), widgets + 2, "a closed section and a button");
    // Reordered, removed, inserted.
    s.items = vec!["cherry", "apple", "banana"];
    step(&mut doc, &mut cx, &mut s);
    s.items = vec!["banana", "cherry"];
    step(&mut doc, &mut cx, &mut s);
    s.items = vec!["date", "banana", "elder", "cherry", "fig"];
    step(&mut doc, &mut cx, &mut s);
    s.items = vec!["fig", "elder", "date", "cherry", "banana"];
    step(&mut doc, &mut cx, &mut s);
    s.items.clear();
    step(&mut doc, &mut cx, &mut s);
    s.advanced = false;
    s.items = vec!["apple"];
    step(&mut doc, &mut cx, &mut s);
    assert_eq!(cx.len(), widgets - 2 * 3, "two rows fewer");
}

#[test]
fn page_classes_follow_the_code_and_share_one_copy() {
    let (mut doc, mut cx) = mounted();
    // `rows` widgets, the first `classed` with `classes`: past the six a container holds in place.
    let draw = |doc: &mut Document, cx: &mut Context, rows: usize, classed: usize, classes: &str| {
        cx.frame(doc, |ui| {
            ui.group(|ui| {
                for k in 0..rows {
                    if k < classed && !classes.is_empty() {
                        ui.class(classes);
                    }
                    ui.text(format_args!("row {k}"));
                }
            })
        });
        assert!(cx.problems().is_empty(), "{:?}", cx.problems());
        doc.update(viewport());
        let group = doc.tree().children(doc.element_by_id("ui").unwrap()).next().unwrap();
        doc.tree()
            .children(group)
            .map(|n| {
                let e = doc.tree().element(n).unwrap();
                let names: Vec<&str> = e.classes.iter().map(|&c| doc.atoms().name(c)).collect();
                let attr = e.attr(doc.atoms().get("class").unwrap()).unwrap().value.to_string();
                assert_eq!(attr, names.join(" "), "the attribute is spelled from the classes");
                let text = doc
                    .tree()
                    .children(n)
                    .filter_map(|t| doc.tree().node(t).text())
                    .collect::<String>();
                (text, attr)
            })
            .collect::<Vec<_>>()
    };
    let rows = draw(&mut doc, &mut cx, 9, 9, "a b");
    assert_eq!(rows.len(), 9);
    assert!(
        rows.iter()
            .enumerate()
            .all(|(k, (t, c))| *t == format!("row {k}") && c == "sp-text a b")
    );
    assert_eq!(cx.class_sets.by_text.len(), 1, "nine widgets, one copy");
    assert_eq!(cx.class_sets.entries[0].1, 9);

    let rows = draw(&mut doc, &mut cx, 9, 4, "b c");
    assert!(rows[..4].iter().all(|(_, c)| c == "sp-text b c"));
    assert!(rows[4..].iter().all(|(_, c)| c == "sp-text"));
    assert_eq!(cx.class_sets.by_text.len(), 1, "the old one let go of");

    // Removed widgets let go of theirs, and an entry let go of is used again.
    draw(&mut doc, &mut cx, 2, 2, "b c");
    assert_eq!(
        cx.class_sets.entries.iter().find(|e| e.0.is_some()).map(|e| e.1),
        Some(2)
    );
    let rows = draw(&mut doc, &mut cx, 3, 3, "d");
    assert!(rows.iter().all(|(_, c)| c == "sp-text d"));
    assert_eq!(cx.class_sets.by_text.len(), 1);
    assert_eq!(
        cx.class_sets.entries.len(),
        2,
        "no more than two were ever held at once"
    );
    let rows = draw(&mut doc, &mut cx, 3, 0, "");
    assert!(rows.iter().all(|(_, c)| c == "sp-text"));
    assert!(cx.class_sets.by_text.is_empty());

    // A container grown past its room in place and shrunk again keeps its widgets in order.
    for n in [12, 5, 7, 6, 1] {
        let rows = draw(&mut doc, &mut cx, n, 0, "");
        let texts: Vec<String> = rows.into_iter().map(|(t, _)| t).collect();
        assert_eq!(texts, (0..n).map(|k| format!("row {k}")).collect::<Vec<_>>());
    }
}

#[test]
fn rows_keep_their_elements_when_reordered() {
    let (mut doc, mut cx) = mounted();
    let mut s = State::default();
    step(&mut doc, &mut cx, &mut s);
    let row_of = |cx: &Context, item: &str| {
        let seed = cx.slots.iter().find(|w| w.kind == Kind::Window).unwrap().id;
        let mut h = FastHasher::default();
        std::hash::Hash::hash(&item, &mut h);
        let id = mix(mix(mix(seed, h.finish()), Kind::Row as u64), 1 | 1 << 40);
        cx.slots[cx.by_id[&id] as usize].node
    };
    let banana = row_of(&cx, "banana");
    s.items = vec!["cherry", "banana", "apple"];
    step(&mut doc, &mut cx, &mut s);
    assert_eq!(row_of(&cx, "banana"), banana);
}

#[test]
fn clicks_reach_their_widgets() {
    let (mut doc, mut cx) = mounted();
    let mut s = State::default();
    let mut ids = Vec::new();
    cx.frame(&mut doc, |ui| {
        ui.window("Stats", |ui| {
            ids.push(ui.button("Go").node());
            ids.push(ui.checkbox("Vsync", &mut s.vsync).node());
            ids.push(ui.slider("Volume", &mut s.volume, 0.0..=10.0).node());
        });
    });
    doc.update(viewport());
    let center = |doc: &Document, n: NodeId| {
        let r = drawn_rect(doc, n).unwrap();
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
    let (go, check) = (center(&doc, ids[0]), center(&doc, ids[1]));
    click(&mut doc, go);
    click(&mut doc, check);
    // On the slider's track, three quarters along.
    let track = cx.slots[cx.by_node[&ids[2]].0 as usize].handle.unwrap();
    let r = drawn_rect(&doc, track).unwrap();
    click(&mut doc, (r.x + r.w * 0.75, r.y + r.h / 2.0));
    let mut clicked = false;
    let mut changed = (false, false);
    cx.frame(&mut doc, |ui| {
        ui.window("Stats", |ui| {
            clicked = ui.button("Go").clicked();
            changed.0 = ui.checkbox("Vsync", &mut s.vsync).changed();
            changed.1 = ui.slider("Volume", &mut s.volume, 0.0..=10.0).changed();
        });
    });
    assert!(clicked);
    assert_eq!(changed, (true, true));
    assert!(!s.vsync);
    assert!((s.volume - 7.5).abs() < 0.01, "{}", s.volume);
    // Taken once.
    cx.frame(&mut doc, |ui| {
        ui.window("Stats", |ui| {
            clicked = ui.button("Go").clicked();
            ui.checkbox("Vsync", &mut s.vsync);
        });
    });
    assert!(!clicked);
    assert!(!s.vsync);
}

#[test]
fn a_window_drags_by_its_title() {
    let (mut doc, mut cx) = mounted();
    let build =
        |doc: &mut Document, cx: &mut Context| cx.frame(doc, |ui| ui.window("Drag me", |ui| ui.text("x").node()));
    let text = build(&mut doc, &mut cx);
    doc.update(viewport());
    let window = doc
        .tree()
        .node(doc.tree().node(text).parent().unwrap())
        .parent()
        .unwrap();
    let before = doc.translate(window).unwrap();
    assert_eq!(before, (20.0, 20.0), "the first window's place");
    let title = doc.tree().children(window).next().unwrap();
    let t = drawn_rect(&doc, title).unwrap();
    let (x, y) = (t.x + 10.0, t.y + t.h / 2.0);
    doc.input(
        User::FIRST,
        Input::PointerDown {
            pointer: Pointer::mouse(x, y),
            button: Button::Primary,
        },
    );
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(x + 50.0, y + 20.0)));
    build(&mut doc, &mut cx);
    let damage = doc.update(viewport());
    assert!(matches!(damage, Damage::Paint(_)), "a move is repainted: {damage:?}");
    assert_eq!(doc.translate(window), Some((before.0 + 50.0, before.1 + 20.0)));
    doc.input(
        User::FIRST,
        Input::PointerUp {
            pointer: Pointer::mouse(x + 50.0, y + 20.0),
            button: Button::Primary,
        },
    );
    doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(x + 90.0, y + 90.0)));
    build(&mut doc, &mut cx);
    assert_eq!(
        doc.translate(window),
        Some((before.0 + 50.0, before.1 + 20.0)),
        "let go"
    );
}

#[test]
fn collapsing_sections_open_and_close() {
    let (mut doc, mut cx) = mounted();
    let mut ran = false;
    cx.frame(&mut doc, |ui| {
        ran = ui.collapsing("More", |ui| ui.text("inside")).is_some()
    });
    assert!(!ran);
    doc.update(viewport());
    let root = doc.element_by_id("ui").unwrap();
    let section = doc.tree().children(root).next().unwrap();
    let head = doc.tree().children(section).next().unwrap();
    let r = doc.element_rect(head).unwrap();
    let p = Pointer::mouse(r.x + 5.0, r.y + r.h / 2.0);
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
    cx.frame(&mut doc, |ui| {
        ran = ui.collapsing("More", |ui| ui.text("inside")).is_some()
    });
    assert!(ran);
    let widgets = cx.len();
    cx.frame(&mut doc, |ui| {
        ran = ui.collapsing("More", |ui| ui.text("inside")).is_some()
    });
    assert!(ran, "stays open");
    assert_eq!(cx.len(), widgets);
    // Opened first with `default_open`.
    cx.frame(&mut doc, |ui| {
        ran = ui.default_open().tree_node("Tree", |ui| ui.text("leaf")).is_some()
    });
    assert!(ran);
}

#[test]
fn typing_edits_the_string() {
    let (mut doc, mut cx) = mounted();
    let mut name = String::from("ab");
    let mut field = None;
    cx.frame(&mut doc, |ui| field = Some(ui.input_text("Name", &mut name).node()));
    doc.update(viewport());
    let input = doc.tree().children(field.unwrap()).next().unwrap();
    assert_eq!(doc.value(input), Some("ab"));
    doc.focus(User::FIRST, Some(input), sprig_document::FocusFrom::Script);
    doc.input(User::FIRST, Input::Text("c"));
    let mut changed = false;
    cx.frame(&mut doc, |ui| changed = ui.input_text("Name", &mut name).changed());
    assert!(changed);
    assert_eq!(name, "abc");
    // And the code changing the string changes the field.
    name = "xyz".into();
    cx.frame(&mut doc, |ui| _ = ui.input_text("Name", &mut name));
    assert_eq!(doc.value(input), Some("xyz"));
}

/// The context takes the page's animation events each frame, so they don't pile up in the document, and offers
/// them; the caret's blink reports nothing.
#[test]
fn animation_events_are_taken_each_frame() {
    use sprig_document::AnimationEventKind;
    let (mut doc, mut cx) = mounted();
    doc.set_stylesheet(
        "pulse",
        "@keyframes pulse { to { opacity: 0.5 } } .pulse { animation: pulse 1s linear infinite }",
    );
    let mut name = String::from("ab");
    let mut draw = |doc: &mut Document, cx: &mut Context| {
        let mut field = None;
        cx.frame(doc, |ui| {
            ui.class("pulse");
            ui.text("beat");
            field = Some(ui.input_text("Name", &mut name).node());
        });
        doc.update(viewport());
        field.unwrap()
    };
    let field = draw(&mut doc, &mut cx);
    let input = doc.tree().children(field).next().unwrap();
    doc.focus(User::FIRST, Some(input), sprig_document::FocusFrom::Script);
    doc.set_time(0.25);
    draw(&mut doc, &mut cx);
    let kinds = |cx: &Context| {
        cx.animation_events()
            .iter()
            .map(|e| (e.name.to_string(), e.kind))
            .collect::<Vec<_>>()
    };
    assert_eq!(kinds(&cx), [("pulse".to_string(), AnimationEventKind::Start)]);
    for k in 1..=4 {
        // A frame takes what the update before it reported: here, the update at this time.
        doc.set_time(f64::from(k) + 0.25);
        draw(&mut doc, &mut cx);
        draw(&mut doc, &mut cx);
        assert_eq!(
            kinds(&cx),
            [("pulse".to_string(), AnimationEventKind::Iteration)],
            "and not the caret's"
        );
    }
    let mut left = Vec::new();
    doc.drain_animation_events(&mut left);
    assert!(left.is_empty(), "the context took them");
}

#[test]
fn duplicate_ids_are_reported_and_kept_apart() {
    let (mut doc, mut cx) = mounted();
    let line = line!() + 3;
    cx.frame(&mut doc, |ui| {
        ui.button("Save");
        ui.button("Save");
        ui.button("Save##2");
    });
    let problems = cx.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].location.line(), line);
    assert!(problems[0].message.contains("same id"));
    assert_eq!(cx.len(), 3);
    doc.update(viewport());
    cx.frame(&mut doc, |ui| {
        ui.button("Save");
        ui.button("Save");
        ui.button("Save##2");
    });
    assert_eq!(cx.len(), 3, "kept apart from frame to frame");
    assert_eq!(doc.update(viewport()), Damage::None);
}

#[test]
fn html_is_parsed_again_only_when_it_changes() {
    let (mut doc, mut cx) = mounted();
    // Underlined, not bold: the fonts a page loads are numbered as they're loaded, which a fresh page would
    // number apart.
    cx.frame(&mut doc, |ui| _ = ui.html("<u>under</u> text"));
    doc.update(viewport());
    cx.frame(&mut doc, |ui| _ = ui.html("<u>under</u> text"));
    assert_eq!(doc.update(viewport()), Damage::None);
    cx.frame(&mut doc, |ui| _ = ui.html("<span>other</span>"));
    doc.update(viewport());
    let dl = doc.current().unwrap().display_list.clone();
    let (mut fresh_doc, mut fresh_cx) = mounted();
    fresh_cx.frame(&mut fresh_doc, |ui| _ = ui.html("<span>other</span>"));
    assert_eq!(dl, fresh_doc.frame(viewport()).display_list);
}

#[test]
fn the_theme_checks_clean() {
    let (mut doc, mut cx) = mounted();
    let mut s = State {
        advanced: true,
        ..State::default()
    };
    cx.frame(&mut doc, |ui| build(ui, &mut s));
    doc.update(viewport());
    let found = doc.diagnostics();
    assert!(found.is_empty(), "{}", doc.render_diagnostics(&found));
}

/// With no markup at all, the UI is the whole page: its body, filling the view in the theme's colors, with
/// windows where `at` starts them. A page with no body gets one.
#[test]
fn a_context_needs_no_markup() {
    let mut doc = Document::new();
    let mut cx = Context::new(&mut doc);
    let body = doc.body().unwrap();
    let mut clicks = 0;
    let mut frame = |doc: &mut Document, cx: &mut Context| {
        cx.frame(doc, |ui| {
            ui.at(40.0, 30.0).window("Placed", |ui| {
                if ui.button("Go").clicked() {
                    clicks += 1;
                }
            });
            ui.window("Cascaded", |ui| ui.text("here"));
        });
        doc.update(viewport());
    };
    frame(&mut doc, &mut cx);
    let windows: Vec<_> = doc
        .tree()
        .children(body)
        .filter(|&n| doc.tree().element(n).is_some())
        .collect();
    assert_eq!(windows.len(), 2);
    assert_eq!(doc.translate(windows[0]), Some((40.0, 30.0)));
    // The second window still starts in the cascade, as the second one there.
    assert_eq!(doc.translate(windows[1]), Some((50.0, 50.0)));
    let rect = doc.element_rect(body).unwrap();
    assert_eq!((rect.x, rect.y, rect.w, rect.h), (0.0, 0.0, 800.0, 600.0));
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let live = doc.current().unwrap().display_list.clone();
    assert_eq!(live, doc.frame(viewport()).display_list);

    let mut bare = Document::from_html("bare.html", "");
    assert_eq!(bare.body(), None);
    let mut cx = Context::new(&mut bare);
    assert!(bare.body().is_some());
    cx.frame(&mut bare, |ui| ui.text("hello"));
    bare.update(viewport());
}
