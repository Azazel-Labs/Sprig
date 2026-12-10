//! The scenes in Sprig, the way a host runs them: change the document, update, upload what changed. The
//! host's submission, which it makes every frame to draw anyway, is left out of the time.

use std::cell::RefCell;
use std::rc::Rc;

use sprig::{Damage, Document, NodeId, User, Viewport, VirtualList};
use sprig_wgpu::{Renderer, wgpu};

use crate::scenes::{
    BUTTONS_HEIGHT, DASHBOARD_HEIGHT, EFFECT_CARDS, EFFECT_COLUMNS, EFFECTS_HEIGHT, FEED_ROWS, LIST_HEIGHT, LONG_ROWS,
    NARROW, NUMBERS_HEIGHT, SPINNER_JSON, SPINNERS_HEIGHT, STRESS_HTML, STRESS_PANE, Scene, WIDTH, buttons_html,
    dashboard_html, effects_html, inline_dashboard_html, live_number, long_list_html, numbers_html, row_label_into,
    rows_html, scroll_offset, spinner_time, spinners_html, value_into,
};
use crate::{Frames, Stats, measure_with};

pub(crate) struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Made for each scene and let go of after, so what a scene holds includes it, as the other libraries'
    /// contexts are made in each.
    renderer: Option<Renderer>,
    /// The frame's command encoder, which the uploads are recorded into.
    encoder: Rc<RefCell<Option<wgpu::CommandEncoder>>>,
}

impl Gpu {
    fn renderer(&self) -> Renderer {
        let mut renderer = Renderer::new(&self.device, wgpu::TextureFormat::Rgba8Unorm);
        // Cleared first, as the other libraries' frames are.
        renderer.set_backdrop(Some(wgpu::Color::WHITE));
        renderer
    }
}

pub struct Sprig {
    gpu: Option<Gpu>,
}

pub(crate) fn viewport(width: f32, height: f32) -> Viewport {
    Viewport {
        width,
        height,
        auto_height: true,
    }
}

/// Uploads what an update changed, if there's a GPU, and returns the bytes written. A frame that changed nothing
/// still moves the renderer's clock, as a host's does: transitions and effects draw from it.
pub(crate) fn upload(gpu: &mut Option<Gpu>, doc: &mut Document, damage: Damage) -> u64 {
    let Some(g) = gpu else { return 0 };
    let Some(renderer) = g.renderer.as_mut() else { return 0 };
    let Some((frame, engine)) = doc.current_with_engine() else {
        return 0;
    };
    match damage {
        Damage::None => renderer.set_time(frame.display_list.time),
        Damage::Paint(ranges) => {
            renderer.patch(&g.device, &g.queue, &frame.display_list, &ranges, engine);
            doc.give_back(ranges);
        }
        Damage::Splice(edit) => {
            renderer.splice(&g.device, &g.queue, &frame.display_list, &edit, engine);
            doc.give_back_splice(edit);
        }
        Damage::Full => renderer.prepare(&g.device, &g.queue, &frame.display_list, engine),
    }
    let mut encoder = g.encoder.borrow_mut();
    let encoder = encoder.get_or_insert_with(|| g.device.create_command_encoder(&Default::default()));
    renderer.record_uploads(encoder);
    renderer.uploaded()
}

/// The elements of a document whose selector starts with `tag`.
pub(crate) fn elements(doc: &Document, tag: &str) -> Vec<NodeId> {
    doc.tree()
        .descendants(doc.tree().root())
        .filter(|&n| doc.tree().element(n).is_some() && doc.selector(n).split(['.', '#']).next() == Some(tag))
        .collect()
}

impl Sprig {
    pub fn new(gpu: Option<(wgpu::Device, wgpu::Queue)>) -> Sprig {
        Sprig {
            gpu: gpu.map(|(device, queue)| Gpu {
                device,
                queue,
                renderer: None,
                encoder: Rc::default(),
            }),
        }
    }

    pub fn run(&mut self, scene: Scene, frames: Frames) -> Stats {
        self.hosted(|gpu, submit| scene_in(gpu, submit, scene, frames))
    }

    /// Runs `scene` with a renderer of its own, and the host's submission to call after each frame.
    pub(crate) fn hosted(&mut self, scene: impl FnOnce(&mut Option<Gpu>, &mut dyn FnMut()) -> Stats) -> Stats {
        if let Some(g) = &mut self.gpu {
            g.renderer = Some(g.renderer());
        }
        // The host submits the frame and starts the next.
        let host = self
            .gpu
            .as_ref()
            .map(|g| (g.device.clone(), g.queue.clone(), g.encoder.clone()));
        let mut submit = || {
            if let Some((device, queue, encoder)) = &host {
                let mut encoder = encoder.borrow_mut();
                if let Some(e) = encoder.take() {
                    queue.submit([e.finish()]);
                }
                *encoder = Some(device.create_command_encoder(&Default::default()));
            }
        };
        let stats = scene(&mut self.gpu, &mut submit);
        if let Some(g) = &mut self.gpu {
            g.renderer = None;
        }
        stats
    }
}

/// Starts from nothing to a first frame, with `start` making the document and changing it as it likes, then
/// updates and uploads it. A new renderer for every start, so glyphs are rasterized again, made beforehand and let
/// go of afterward: compiling shaders and destroying pipelines are the GPU backend's cost, which the other
/// libraries' numbers don't include either.
pub(crate) fn startup(
    gpu: &mut Option<Gpu>,
    submit: &mut dyn FnMut(),
    frames: Frames,
    mut start: impl FnMut() -> Document,
) -> Stats {
    let mut fresh: Vec<Renderer> = gpu
        .as_ref()
        .map(|g| (0..frames.warmup + frames.timed).map(|_| g.renderer()).collect())
        .unwrap_or_default();
    let mut used = Vec::with_capacity(fresh.len());
    let stats = measure_with(
        frames,
        |_| {
            let mut doc = start();
            let damage = doc.update(viewport(WIDTH, DASHBOARD_HEIGHT));
            if let (Some(g), Some(r)) = (gpu.as_mut(), fresh.pop()) {
                used.push(g.renderer.replace(r));
            }
            upload(gpu, &mut doc, damage)
        },
        submit,
    );
    drop(used);
    stats
}

fn scene_in(gpu: &mut Option<Gpu>, mut submit: &mut dyn FnMut(), scene: Scene, frames: Frames) -> Stats {
    match scene {
        Scene::Startup => {
            let html = dashboard_html();
            startup(gpu, submit, frames, || Document::from_html("dashboard.html", &html))
        }
        Scene::InlineStartup => {
            let html = inline_dashboard_html();
            startup(gpu, submit, frames, || Document::from_html("dashboard.html", &html))
        }
        Scene::Idle => {
            let mut doc = Document::from_html("dashboard.html", &dashboard_html());
            let damage = doc.update(viewport(WIDTH, DASHBOARD_HEIGHT));
            upload(gpu, &mut doc, damage);
            measure_with(
                frames,
                |_| {
                    let damage = doc.update(viewport(WIDTH, DASHBOARD_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Hover => {
            let mut doc = Document::from_html("buttons.html", &buttons_html());
            let damage = doc.update(viewport(WIDTH, BUTTONS_HEIGHT));
            upload(gpu, &mut doc, damage);
            let frame = doc.current().expect("a frame");
            let centers: Vec<(f32, f32)> = elements(&doc, "button")
                .into_iter()
                .filter_map(|n| frame.layout.box_of(n))
                .map(|b| (b.rect.x + b.rect.w / 2.0, b.rect.y + b.rect.h / 2.0))
                .collect();
            measure_with(
                frames,
                |i| {
                    let (x, y) = centers[i % centers.len()];
                    let target = doc.hit_test(x, y);
                    doc.set_hovered(User::FIRST, target);
                    let damage = doc.update(viewport(WIDTH, BUTTONS_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::LiveNumbers => {
            let mut doc = Document::from_html("numbers.html", &numbers_html());
            let damage = doc.update(viewport(WIDTH, NUMBERS_HEIGHT));
            upload(gpu, &mut doc, damage);
            let texts: Vec<NodeId> = elements(&doc, "span")
                .into_iter()
                .filter_map(|n| doc.tree().children(n).next())
                .collect();
            let mut buf = String::new();
            measure_with(
                frames,
                |i| {
                    for (k, &t) in texts.iter().enumerate() {
                        live_number(k, i + 1, &mut buf);
                        doc.set_text(t, &buf);
                    }
                    let damage = doc.update(viewport(WIDTH, NUMBERS_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Restyle => {
            let mut doc = Document::from_html("dashboard.html", &dashboard_html());
            let damage = doc.update(viewport(WIDTH, DASHBOARD_HEIGHT));
            upload(gpu, &mut doc, damage);
            let html = elements(&doc, "html")[0];
            measure_with(
                frames,
                |i| {
                    doc.set_class(html, "dark", i % 2 == 0);
                    let damage = doc.update(viewport(WIDTH, DASHBOARD_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Spinners => {
            let mut doc = Document::from_html("spinners.html", &spinners_html());
            doc.set_animation("spinner.json", SPINNER_JSON)
                .expect("the spinner parses");
            let damage = doc.update(viewport(WIDTH, SPINNERS_HEIGHT));
            upload(gpu, &mut doc, damage);
            measure_with(
                frames,
                |i| {
                    doc.set_time(spinner_time(i));
                    let damage = doc.update(viewport(WIDTH, SPINNERS_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Stress => {
            let mut doc = Document::from_html("stress.html", STRESS_HTML);
            // The playground logs animation events, and names each event's element.
            doc.set_event_log(true);
            let (width, height) = STRESS_PANE;
            let damage = doc.update(viewport(width, height));
            upload(gpu, &mut doc, damage);
            measure_with(
                frames,
                |i| {
                    doc.set_time(spinner_time(i));
                    let damage = doc.update(viewport(width, height));
                    for e in doc.animation_events() {
                        std::hint::black_box(doc.selector(e.node));
                    }
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Effects => {
            let mut doc = Document::from_html("effects.html", &effects_html());
            doc.register_effect("lightning", sprig::fx::lightning::Lightning::default());
            let damage = doc.update(viewport(WIDTH, EFFECTS_HEIGHT));
            upload(gpu, &mut doc, damage);
            let cards = elements(&doc, "div")[1..].to_vec();
            measure_with(
                frames,
                |i| {
                    doc.set_time(spinner_time(i));
                    if i % 30 == 0 {
                        // A row warms up, and the one before it cools down.
                        let rows = EFFECT_CARDS / EFFECT_COLUMNS;
                        let (row, last) = ((i / 30) % rows, (i / 30 + rows - 1) % rows);
                        for k in 0..EFFECT_COLUMNS {
                            doc.set_class(cards[last * EFFECT_COLUMNS + k], "hot", false);
                            doc.set_class(cards[row * EFFECT_COLUMNS + k], "hot", true);
                        }
                    }
                    let damage = doc.update(viewport(WIDTH, EFFECTS_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Scrolling => {
            let mut doc = Document::from_html("rows.html", &rows_html());
            let damage = doc.update(viewport(WIDTH, LIST_HEIGHT));
            upload(gpu, &mut doc, damage);
            let list = elements(&doc, "div")[0];
            measure_with(
                frames,
                |i| {
                    doc.scroll_to(list, (0.0, scroll_offset(i)));
                    let damage = doc.update(viewport(WIDTH, LIST_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::LongList => {
            let mut doc = Document::from_html("long-list.html", &long_list_html());
            doc.update(viewport(WIDTH, LIST_HEIGHT));
            let scroller = elements(&doc, "div")[0];
            let mut list = VirtualList::new(&mut doc, scroller, LONG_ROWS).expect("the list has a template");
            let mut text = String::new();
            let mut bind = move |doc: &mut Document, row: &sprig::Row, k: usize| bind_row(doc, row, k, &mut text);
            list.sync(&mut doc, &mut bind);
            let damage = doc.update(viewport(WIDTH, LIST_HEIGHT));
            upload(gpu, &mut doc, damage);
            measure_with(
                frames,
                |i| {
                    doc.scroll_to(scroller, (0.0, scroll_offset(i)));
                    list.sync(&mut doc, &mut bind);
                    let damage = doc.update(viewport(WIDTH, LIST_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Feed => {
            // Rows for the items in view, as the other libraries' clippers draw: item `r` is row number
            // `newest - r`, and a new item at the top moves the rows down and binds one.
            let mut doc = Document::from_html("feed.html", &long_list_html());
            doc.update(viewport(WIDTH, LIST_HEIGHT));
            let scroller = elements(&doc, "div")[0];
            let mut list = VirtualList::new(&mut doc, scroller, FEED_ROWS).expect("the feed has a template");
            let mut text = String::new();
            let newest = FEED_ROWS - 1;
            list.sync(&mut doc, |doc, row, r| bind_row(doc, row, newest - r, &mut text));
            let damage = doc.update(viewport(WIDTH, LIST_HEIGHT));
            upload(gpu, &mut doc, damage);
            measure_with(
                frames,
                |i| {
                    list.remove(&mut doc, FEED_ROWS - 1, 1);
                    list.insert(&mut doc, 0, 1);
                    let newest = FEED_ROWS + i;
                    list.sync(&mut doc, |doc, row, r| bind_row(doc, row, newest - r, &mut text));
                    let damage = doc.update(viewport(WIDTH, LIST_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
        Scene::Resize => {
            let mut doc = Document::from_html("dashboard.html", &dashboard_html());
            let damage = doc.update(viewport(WIDTH, DASHBOARD_HEIGHT));
            upload(gpu, &mut doc, damage);
            measure_with(
                frames,
                |i| {
                    let width = if i % 2 == 0 { NARROW } else { WIDTH };
                    let damage = doc.update(viewport(width, DASHBOARD_HEIGHT));
                    upload(gpu, &mut doc, damage)
                },
                &mut submit,
            )
        }
    }
}

/// Fills a list's row in with row number `k`'s label and value.
fn bind_row(doc: &mut Document, row: &sprig::Row, k: usize, text: &mut String) {
    row_label_into(k, text);
    doc.set_text(row.texts[0], text);
    value_into(k, text);
    doc.set_text(row.texts[1], text);
}
