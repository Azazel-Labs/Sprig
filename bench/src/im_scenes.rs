//! The scenes in Sprig's immediate mode (`sprig-im`): the whole UI built every frame, as in Dear ImGui and egui,
//! with the widgets kept in a document between frames, so only what changed reaches the page. Then the document
//! updates and uploads what changed, as Sprig's own scenes do.

use sprig::im::{Context, Ui};
use sprig::{Document, User};

use crate::scenes::{
    BUTTON_COLUMNS, BUTTONS, BUTTONS_HEIGHT, CARD_COLUMNS, CARDS, DASHBOARD_HEIGHT, FEED_ROWS, LIST_HEIGHT, LONG_ROWS,
    NARROW, NUMBER_COLUMNS, NUMBERS, NUMBERS_HEIGHT, ROWS, SPINNER, SPINNER_COLUMNS, SPINNER_GAP, SPINNER_JSON,
    SPINNERS, SPINNERS_HEIGHT, Scene, WIDTH, button_label, label, live_number, row_label, row_label_into,
    scroll_offset, spinner_time, value, value_into,
};
use crate::sprig_scenes::{Gpu, Sprig, elements, startup, upload, viewport};
use crate::{Frames, Stats, measure_with};

/// The page the widgets go in: `#ui`, with the scene's own styles on top of the widgets' theme.
fn page(style: &str) -> String {
    format!(
        r#"<html><head><style>
        body {{ margin: 0; background: #12141a }}
        #ui {{ padding: 8px }}
        .light .sp-root {{ --sp-bg: #f4f5f7; --sp-panel: #ffffff; --sp-raised: #ffffff; --sp-hover: #dde3ff;
                           --sp-line: #dde0e8; --sp-text: #1c2030; --sp-muted: #667085; --sp-accent: #5b5bd6 }}
        .light body {{ background: #f4f5f7 }}
        {style}
        </style></head><body><div id="ui"></div></body></html>"#
    )
}

const DASHBOARD: &str = r#"
    .card { background: var(--sp-panel); border: 1px solid var(--sp-line); border-radius: 6px; padding: 8px }
    .label { color: var(--sp-muted); font-size: 11px }
    .value { font-size: 18px; font-weight: 700 }
"#;

const LIST: &str = r#"
    #ui { height: 600px; overflow-y: scroll; padding: 0 }
    .row { justify-content: space-between; padding: 2px 8px; border-bottom: 1px solid var(--sp-line) }
"#;

/// A page mounted with its widgets' context.
fn mounted(name: &str, style: &str) -> (Document, Context) {
    let mut doc = Document::from_html(name, &page(style));
    let root = doc.element_by_id("ui").expect("the page has #ui");
    let cx = Context::mount(&mut doc, root).expect("the widgets mount");
    (doc, cx)
}

struct Dashboard {
    labels: Vec<String>,
    values: Vec<String>,
}

impl Dashboard {
    fn new() -> Dashboard {
        Dashboard {
            labels: (0..CARDS).map(label).collect(),
            values: (0..CARDS).map(value).collect(),
        }
    }

    fn draw(&self, ui: &mut Ui) {
        ui.grid(CARD_COLUMNS as u16, |ui| {
            for i in 0..CARDS {
                ui.class("card").group(|ui| {
                    ui.class("label").text(&self.labels[i]);
                    ui.class("value").text(&self.values[i]);
                    ui.button("Open");
                });
            }
        });
    }
}

/// A list of `count` rows in the scrolling `#ui`, scrolled `offset` down, built only for the rows in view, as a
/// list clipper does: space stands in for the rest. `row` builds row `k`'s widgets.
fn clipped(ui: &mut Ui, count: usize, height: f32, offset: f32, mut row: impl FnMut(&mut Ui, usize)) {
    let first = ((offset / height) as usize).min(count);
    let last = (((offset + LIST_HEIGHT) / height).ceil() as usize + 1).min(count);
    ui.space(first as f32 * height);
    for k in first..last {
        ui.class("row").row(|ui| row(ui, k));
    }
    ui.space((count - last) as f32 * height);
}

/// How tall a list row is: built once and measured, as a list clipper measures its first row.
fn row_height(doc: &mut Document, cx: &mut Context) -> f32 {
    cx.frame(doc, |ui| {
        clipped(ui, 1, 1.0, 0.0, |ui, _| {
            ui.text("Row");
            ui.text("0");
        })
    });
    doc.update(viewport(WIDTH, LIST_HEIGHT));
    let root = doc.element_by_id("ui").expect("the page has #ui");
    let row = doc
        .tree()
        .node(root)
        .first_child()
        .and_then(|n| doc.tree().node(n).next_sibling());
    row.and_then(|r| doc.element_rect(r)).map_or(20.0, |r| r.h)
}

impl Sprig {
    pub fn run_im(&mut self, scene: Scene, frames: Frames) -> Stats {
        self.hosted(|gpu, submit| scene_in(gpu, submit, scene, frames))
    }
}

fn scene_in(gpu: &mut Option<Gpu>, mut submit: &mut dyn FnMut(), scene: Scene, frames: Frames) -> Stats {
    match scene {
        Scene::InlineStartup | Scene::Effects | Scene::Stress => unreachable!("a scene for Sprig only"),
        Scene::Startup => {
            let d = Dashboard::new();
            startup(gpu, submit, frames, || {
                let (mut doc, mut cx) = mounted("dashboard.html", DASHBOARD);
                cx.frame(&mut doc, |ui| d.draw(ui));
                doc
            })
        }
        Scene::Idle | Scene::Restyle | Scene::Resize => {
            let d = Dashboard::new();
            let (mut doc, mut cx) = mounted("dashboard.html", DASHBOARD);
            let html = elements(&doc, "html").first().copied();
            cx.frame(&mut doc, |ui| d.draw(ui));
            assert!(cx.problems().is_empty(), "{:?}", cx.problems());
            let damage = doc.update(viewport(WIDTH, DASHBOARD_HEIGHT));
            upload(gpu, &mut doc, damage);
            measure_with(
                frames,
                |i| {
                    if scene == Scene::Restyle
                        && let Some(html) = html
                    {
                        doc.set_class(html, "light", i % 2 == 0);
                    }
                    cx.frame(&mut doc, |ui| d.draw(ui));
                    let width = if scene == Scene::Resize && i % 2 == 0 {
                        NARROW
                    } else {
                        WIDTH
                    };
                    let damage = doc.update(viewport(width, DASHBOARD_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Hover => {
            let labels: Vec<String> = (0..BUTTONS).map(button_label).collect();
            let (mut doc, mut cx) = mounted("buttons.html", "");
            let mut nodes = Vec::with_capacity(BUTTONS);
            cx.frame(&mut doc, |ui| {
                ui.grid(BUTTON_COLUMNS as u16, |ui| {
                    for l in &labels {
                        nodes.push(ui.button(l).node());
                    }
                })
            });
            let damage = doc.update(viewport(WIDTH, BUTTONS_HEIGHT));
            upload(gpu, &mut doc, damage);
            let centers: Vec<(f32, f32)> = nodes
                .iter()
                .filter_map(|&n| doc.element_rect(n))
                .map(|r| (r.x + r.w / 2.0, r.y + r.h / 2.0))
                .collect();
            measure_with(
                frames,
                |i| {
                    let (x, y) = centers[i % centers.len()];
                    let target = doc.hit_test(x, y);
                    doc.set_hovered(User::FIRST, target);
                    cx.frame(&mut doc, |ui| {
                        ui.grid(BUTTON_COLUMNS as u16, |ui| {
                            for l in &labels {
                                ui.button(l);
                            }
                        })
                    });
                    let damage = doc.update(viewport(WIDTH, BUTTONS_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::LiveNumbers => {
            let (mut doc, mut cx) = mounted("numbers.html", ".n { text-align: right; font-size: 12px }");
            let mut buf = String::new();
            let mut draw = move |doc: &mut Document, cx: &mut Context, frame: usize| {
                cx.frame(doc, |ui| {
                    ui.grid(NUMBER_COLUMNS as u16, |ui| {
                        for k in 0..NUMBERS {
                            live_number(k, frame, &mut buf);
                            ui.class("n").text(&buf);
                        }
                    })
                })
            };
            draw(&mut doc, &mut cx, 0);
            let damage = doc.update(viewport(WIDTH, NUMBERS_HEIGHT));
            upload(gpu, &mut doc, damage);
            measure_with(
                frames,
                |i| {
                    draw(&mut doc, &mut cx, i + 1);
                    let damage = doc.update(viewport(WIDTH, NUMBERS_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Spinners => {
            // The spinners are markup the program hands over: parsed once, and the page animates them.
            let style = format!(
                ".spinners {{ display: grid; grid-template-columns: repeat({SPINNER_COLUMNS}, {SPINNER}px);
                              gap: {SPINNER_GAP}px }}
                 #ui {{ padding: {SPINNER_GAP}px }}
                 lottie {{ width: {SPINNER}px; height: {SPINNER}px }}"
            );
            let mut markup = String::from(r#"<div class="spinners">"#);
            for _ in 0..SPINNERS {
                markup.push_str(r#"<lottie src="spinner.json" loop></lottie>"#);
            }
            markup.push_str("</div>");
            let (mut doc, mut cx) = mounted("spinners.html", &style);
            doc.set_animation("spinner.json", SPINNER_JSON)
                .expect("the spinner parses");
            cx.frame(&mut doc, |ui| ui.html(&markup));
            let damage = doc.update(viewport(WIDTH, SPINNERS_HEIGHT));
            upload(gpu, &mut doc, damage);
            measure_with(
                frames,
                |i| {
                    doc.set_time(spinner_time(i));
                    cx.frame(&mut doc, |ui| ui.html(&markup));
                    let damage = doc.update(viewport(WIDTH, SPINNERS_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Scrolling | Scene::LongList => {
            // Rows by place, as a list clipper's are: scrolling changes what the rows say. The long list writes
            // its text as it goes; the other keeps it, as in Dear ImGui and egui.
            let long = scene == Scene::LongList;
            let count = if long { LONG_ROWS } else { ROWS };
            let (labels, values): (Vec<String>, Vec<String>) = if long {
                Default::default()
            } else {
                ((0..ROWS).map(row_label).collect(), (0..ROWS).map(value).collect())
            };
            let (mut doc, mut cx) = mounted("rows.html", LIST);
            let height = row_height(&mut doc, &mut cx);
            let root = doc.element_by_id("ui").expect("the page has #ui");
            let mut text = String::new();
            let mut frame = |doc: &mut Document, cx: &mut Context, offset: f32| {
                cx.frame(doc, |ui| {
                    clipped(ui, count, height, offset, |ui, k| {
                        if long {
                            row_label_into(k, &mut text);
                            ui.text(&text);
                            value_into(k, &mut text);
                            ui.text(&text);
                        } else {
                            ui.text(&labels[k]);
                            ui.text(&values[k]);
                        }
                    })
                })
            };
            frame(&mut doc, &mut cx, 0.0);
            assert!(cx.problems().is_empty(), "{:?}", cx.problems());
            let damage = doc.update(viewport(WIDTH, LIST_HEIGHT));
            upload(gpu, &mut doc, damage);
            measure_with(
                frames,
                |i| {
                    let offset = scroll_offset(i);
                    doc.scroll_to(root, (0.0, offset));
                    frame(&mut doc, &mut cx, offset);
                    let damage = doc.update(viewport(WIDTH, LIST_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Feed => {
            // Rows by their number, so a new row comes in at the top and the oldest leaves, as elements; their
            // text is kept in a ring, as in Dear ImGui and egui.
            let (mut doc, mut cx) = mounted("feed.html", LIST);
            let mut labels: Vec<String> = (0..FEED_ROWS).map(row_label).collect();
            let mut values: Vec<String> = (0..FEED_ROWS).map(value).collect();
            let draw = |doc: &mut Document, cx: &mut Context, labels: &[String], values: &[String], newest: usize| {
                cx.frame(doc, |ui| {
                    for r in 0..FEED_ROWS {
                        let n = newest - r;
                        let k = n % FEED_ROWS;
                        ui.scope(n, |ui| {
                            ui.class("row").row(|ui| {
                                ui.text(&labels[k]);
                                ui.text(&values[k]);
                            })
                        });
                    }
                })
            };
            draw(&mut doc, &mut cx, &labels, &values, FEED_ROWS - 1);
            assert!(cx.problems().is_empty(), "{:?}", cx.problems());
            let damage = doc.update(viewport(WIDTH, LIST_HEIGHT));
            upload(gpu, &mut doc, damage);
            measure_with(
                frames,
                |i| {
                    let newest = FEED_ROWS + i;
                    row_label_into(newest, &mut labels[newest % FEED_ROWS]);
                    value_into(newest, &mut values[newest % FEED_ROWS]);
                    draw(&mut doc, &mut cx, &labels, &values, newest);
                    let damage = doc.update(viewport(WIDTH, LIST_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
    }
}
