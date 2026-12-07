//! The scenes in Sprig, the way a host runs them: change the document, update, upload what changed. The
//! host's submission, which it makes every frame to draw anyway, is left out of the time.

use std::cell::RefCell;
use std::rc::Rc;

use sprig::{Damage, Document, NodeId, User, Viewport, VirtualList};
use sprig_wgpu::{Renderer, wgpu};

use crate::scenes::{
    BUTTONS_HEIGHT, DASHBOARD_HEIGHT, LIST_HEIGHT, LONG_ROWS, NARROW, NUMBERS_HEIGHT, SPINNER_JSON, SPINNERS_HEIGHT,
    Scene, WIDTH, buttons_html, dashboard_html, live_number, long_list_html, numbers_html, row_label_into, rows_html,
    scroll_offset, spinner_time, spinners_html, value_into,
};
use crate::{Frames, Stats, measure_with};

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    /// The frame's command encoder, which the uploads are recorded into.
    encoder: Rc<RefCell<Option<wgpu::CommandEncoder>>>,
}

impl Gpu {
    fn renderer(&self) -> Renderer {
        Renderer::new(&self.device, wgpu::TextureFormat::Rgba8Unorm)
    }
}

pub struct Sprig {
    gpu: Option<Gpu>,
}

fn viewport(width: f32, height: f32) -> Viewport {
    Viewport {
        width,
        height,
        auto_height: true,
    }
}

/// Uploads what an update changed, if there's a GPU, and returns the bytes written.
fn upload(gpu: &mut Option<Gpu>, doc: &mut Document, damage: Damage) -> u64 {
    let Some(g) = gpu else { return 0 };
    let Some((frame, engine)) = doc.current_with_engine() else {
        return 0;
    };
    match damage {
        Damage::None => return 0,
        Damage::Paint(ranges) => {
            g.renderer
                .patch(&g.device, &g.queue, &frame.display_list, &ranges, engine);
            doc.give_back(ranges);
        }
        Damage::Full => g.renderer.prepare(&g.device, &g.queue, &frame.display_list, engine),
    }
    let mut encoder = g.encoder.borrow_mut();
    let encoder = encoder.get_or_insert_with(|| g.device.create_command_encoder(&Default::default()));
    g.renderer.record_uploads(encoder);
    g.renderer.uploaded()
}

/// The elements of a document whose selector starts with `tag`.
fn elements(doc: &Document, tag: &str) -> Vec<NodeId> {
    doc.tree()
        .descendants(doc.tree().root())
        .filter(|&n| doc.tree().element(n).is_some() && doc.selector(n).split(['.', '#']).next() == Some(tag))
        .collect()
}

impl Sprig {
    pub fn new(gpu: Option<(wgpu::Device, wgpu::Queue)>) -> Sprig {
        Sprig {
            gpu: gpu.map(|(device, queue)| {
                let renderer = Renderer::new(&device, wgpu::TextureFormat::Rgba8Unorm);
                Gpu {
                    device,
                    queue,
                    renderer,
                    encoder: Rc::default(),
                }
            }),
        }
    }

    pub fn run(&mut self, scene: Scene, frames: Frames) -> Stats {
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
        let gpu = &mut self.gpu;
        match scene {
            Scene::FirstFrame => {
                // Each start's page parsed and renderer made beforehand, as an app has them before it shows the
                // page: what's timed is the first update (style, layout, paint) and upload.
                let html = dashboard_html();
                let mut docs: Vec<Document> = (0..frames.warmup + frames.timed)
                    .map(|_| Document::from_html("dashboard.html", &html))
                    .collect();
                let mut fresh: Vec<Renderer> = gpu
                    .as_ref()
                    .map(|g| (0..frames.warmup + frames.timed).map(|_| g.renderer()).collect())
                    .unwrap_or_default();
                let mut used = Vec::with_capacity(fresh.len());
                let mut done = Vec::with_capacity(docs.len());
                let stats = measure_with(
                    frames,
                    |_| {
                        let mut doc = docs.pop().expect("a document for every frame");
                        if let (Some(g), Some(r)) = (gpu.as_mut(), fresh.pop()) {
                            used.push(std::mem::replace(&mut g.renderer, r));
                        }
                        let damage = doc.update(viewport(WIDTH, DASHBOARD_HEIGHT));
                        let bytes = upload(gpu, &mut doc, damage);
                        done.push(doc);
                        bytes
                    },
                    &mut submit,
                );
                drop(used);
                drop(done);
                stats
            }
            Scene::Startup => {
                // A new renderer for every start, so glyphs are rasterized again, made beforehand and let go of
                // afterward: compiling shaders and destroying pipelines are the GPU backend's cost, which the other
                // libraries' numbers don't include either.
                let html = dashboard_html();
                let mut fresh: Vec<Renderer> = gpu
                    .as_ref()
                    .map(|g| (0..frames.warmup + frames.timed).map(|_| g.renderer()).collect())
                    .unwrap_or_default();
                let mut used = Vec::with_capacity(fresh.len());
                let stats = measure_with(
                    frames,
                    |_| {
                        let mut doc = Document::from_html("dashboard.html", &html);
                        let damage = doc.update(viewport(WIDTH, DASHBOARD_HEIGHT));
                        if let (Some(g), Some(r)) = (gpu.as_mut(), fresh.pop()) {
                            used.push(std::mem::replace(&mut g.renderer, r));
                        }
                        upload(gpu, &mut doc, damage)
                    },
                    &mut submit,
                );
                drop(used);
                stats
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
                let mut bind = move |doc: &mut Document, row: &sprig::Row, k: usize| {
                    row_label_into(k, &mut text);
                    doc.set_text(row.texts[0], &text);
                    value_into(k, &mut text);
                    doc.set_text(row.texts[1], &text);
                };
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
}
