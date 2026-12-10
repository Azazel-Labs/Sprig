//! The scenes in egui: the whole UI run every frame, as immediate mode does, its shapes tessellated into meshes,
//! and their vertices and indices uploaded to the GPU, as its renderer would (see [`crate::upload`]).

use egui::epaint::{ImageData, Primitive};
use egui::{Color32, Context, Event, Pos2, RawInput, Rect, Shape, Stroke, Ui, Visuals, pos2, vec2};

use crate::scenes::{
    ARC_RADIUS, ARC_WIDTH, BUTTON_COLUMNS, BUTTONS, BUTTONS_HEIGHT, CARD_COLUMNS, CARDS, DASHBOARD_HEIGHT, FEED_ROWS,
    LIST_HEIGHT, LONG_ROWS, NARROW, NUMBER_COLUMNS, NUMBERS, NUMBERS_HEIGHT, ROWS, SPINNERS, SPINNERS_HEIGHT, Scene,
    WIDTH, button_label, label, live_number, row_label, row_label_into, scroll_offset, spinner, spinner_center,
    spinner_time, value, value_into,
};

/// Segments in a whole circle of the spinner's arc.
const ARC_SEGMENTS: f32 = 48.0;
use crate::upload::{self, Vertex};
use crate::{Frames, Stats, measure, measure_cold};

/// One frame of `content` on a screen of `size`, with `events`. Returns the bytes of vertices and indices.
fn frame(ctx: &Context, size: (f32, f32), events: Vec<Event>, content: impl FnMut(&mut Ui)) -> u64 {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(size.0, size.1))),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, content);
    // Texture changes (the font atlas as glyphs are added) are uploaded too.
    let mut textures = 0;
    for delta in out.textures_delta.set.values().flatten() {
        let ImageData::Color(image) = &delta.image;
        let [w, h] = image.size.map(|v| v as u32);
        let origin = delta.pos.map(|p| p.map(|v| v as u32));
        upload::texture(origin, [w, h], 4, image.as_raw());
        textures += image.as_raw().len();
    }
    out.textures_delta.clear();
    let primitives = ctx.tessellate(out.shapes, out.pixels_per_point);
    let meshes = || {
        primitives.iter().filter_map(|p| match &p.primitive {
            Primitive::Mesh(m) => Some(m),
            Primitive::Callback(_) => None,
        })
    };
    let (vertex_count, index_bytes) = meshes().fold((0, 0), |(v, i), m| {
        (v + m.vertices.len(), i + size_of_val(m.indices.as_slice()))
    });
    upload::stage(
        vertex_count,
        meshes().flat_map(|m| &m.vertices).map(|d| Vertex {
            pos: [d.pos.x, d.pos.y],
            uv: [d.uv.x, d.uv.y],
            color: u32::from_ne_bytes(d.color.to_array()),
        }),
        index_bytes,
        meshes().map(|m| bytemuck::cast_slice(&m.indices)),
    );
    let meshes = vertex_count * size_of::<egui::epaint::Vertex>() + index_bytes;
    (textures + meshes) as u64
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
        egui::Grid::new("cards").num_columns(CARD_COLUMNS).show(ui, |ui| {
            for i in 0..CARDS {
                ui.vertical(|ui| {
                    ui.label(self.labels[i].as_str());
                    ui.label(self.values[i].as_str());
                    ui.push_id(i, |ui| ui.button("Open"));
                });
                if (i + 1) % CARD_COLUMNS == 0 {
                    ui.end_row();
                }
            }
        });
    }
}

pub fn run(scene: Scene, frames: Frames) -> Stats {
    let dash = (WIDTH, DASHBOARD_HEIGHT);
    match scene {
        Scene::InlineStartup | Scene::Effects | Scene::Stress => unreachable!("a scene for Sprig only"),
        Scene::Startup => {
            let d = Dashboard::new();
            measure_cold(frames, |_| {
                let ctx = Context::default();
                frame(&ctx, dash, Vec::new(), |ui| d.draw(ui))
            })
        }
        Scene::Idle => {
            let d = Dashboard::new();
            let ctx = Context::default();
            measure(frames, |_| frame(&ctx, dash, Vec::new(), |ui| d.draw(ui)))
        }
        Scene::Restyle => {
            let d = Dashboard::new();
            let ctx = Context::default();
            measure(frames, |i| {
                ctx.set_visuals(if i % 2 == 0 { Visuals::dark() } else { Visuals::light() });
                frame(&ctx, dash, Vec::new(), |ui| d.draw(ui))
            })
        }
        Scene::Resize => {
            let d = Dashboard::new();
            let ctx = Context::default();
            measure(frames, |i| {
                let width = if i % 2 == 0 { NARROW } else { WIDTH };
                frame(&ctx, (width, DASHBOARD_HEIGHT), Vec::new(), |ui| d.draw(ui))
            })
        }
        Scene::Hover => {
            let size = (WIDTH, BUTTONS_HEIGHT);
            let labels: Vec<String> = (0..BUTTONS).map(button_label).collect();
            let ctx = Context::default();
            let mut centers: Vec<Pos2> = Vec::with_capacity(BUTTONS);
            let buttons = |ui: &mut Ui, mut centers: Option<&mut Vec<Pos2>>| {
                egui::Grid::new("buttons").num_columns(BUTTON_COLUMNS).show(ui, |ui| {
                    for (i, l) in labels.iter().enumerate() {
                        let r = ui.button(l.as_str());
                        if let Some(c) = centers.as_deref_mut() {
                            c.push(r.rect.center());
                        }
                        if (i + 1) % BUTTON_COLUMNS == 0 {
                            ui.end_row();
                        }
                    }
                });
            };
            // A frame for the grid to size itself, and one to learn where the buttons are.
            frame(&ctx, size, Vec::new(), |ui| buttons(ui, None));
            frame(&ctx, size, Vec::new(), |ui| buttons(ui, Some(&mut centers)));
            measure(frames, |i| {
                let at = centers[i % centers.len()];
                frame(&ctx, size, vec![Event::PointerMoved(at)], |ui| buttons(ui, None))
            })
        }
        Scene::Spinners => {
            let size = (WIDTH, SPINNERS_HEIGHT);
            let ctx = Context::default();
            let color = Color32::from_rgb(92, 92, 214);
            measure(frames, |i| {
                let (start, sweep, dot) = spinner(spinner_time(i));
                frame(&ctx, size, Vec::new(), |ui| {
                    let painter = ui.painter();
                    let n = (sweep * ARC_SEGMENTS).ceil().max(2.0) as usize;
                    for k in 0..SPINNERS {
                        let (x, y) = spinner_center(k);
                        let points: Vec<Pos2> = (0..=n)
                            .map(|j| {
                                let a = start + sweep * std::f32::consts::TAU * j as f32 / n as f32;
                                pos2(x + ARC_RADIUS * a.cos(), y + ARC_RADIUS * a.sin())
                            })
                            .collect();
                        painter.add(Shape::line(points, Stroke::new(ARC_WIDTH, color)));
                        painter.add(Shape::circle_filled(pos2(x, y), dot, color));
                    }
                })
            })
        }
        Scene::Scrolling => {
            // `show_rows` runs only the rows in view, as an egui list this long would.
            let size = (WIDTH, LIST_HEIGHT);
            let ctx = Context::default();
            let labels: Vec<String> = (0..ROWS).map(row_label).collect();
            let values: Vec<String> = (0..ROWS).map(value).collect();
            measure(frames, |i| {
                frame(&ctx, size, Vec::new(), |ui| {
                    let row = ui.text_style_height(&egui::TextStyle::Body);
                    egui::ScrollArea::vertical()
                        .max_height(LIST_HEIGHT)
                        .vertical_scroll_offset(scroll_offset(i))
                        .show_rows(ui, row, ROWS, |ui, rows| {
                            for k in rows {
                                ui.horizontal(|ui| {
                                    ui.label(labels[k].as_str());
                                    ui.add_space(WIDTH - 240.0);
                                    ui.label(values[k].as_str());
                                });
                            }
                        });
                })
            })
        }
        Scene::LongList => {
            let size = (WIDTH, LIST_HEIGHT);
            let ctx = Context::default();
            let mut text = String::new();
            measure(frames, |i| {
                frame(&ctx, size, Vec::new(), |ui| {
                    let row = ui.text_style_height(&egui::TextStyle::Body);
                    egui::ScrollArea::vertical()
                        .max_height(LIST_HEIGHT)
                        .vertical_scroll_offset(scroll_offset(i))
                        .show_rows(ui, row, LONG_ROWS, |ui, rows| {
                            for k in rows {
                                ui.horizontal(|ui| {
                                    row_label_into(k, &mut text);
                                    ui.label(text.as_str());
                                    ui.add_space(WIDTH - 240.0);
                                    value_into(k, &mut text);
                                    ui.label(text.as_str());
                                });
                            }
                        });
                })
            })
        }
        Scene::Feed => {
            // The rows' text is kept in a ring: the new row takes the oldest's strings.
            let size = (WIDTH, LIST_HEIGHT);
            let ctx = Context::default();
            let mut labels: Vec<String> = (0..FEED_ROWS).map(row_label).collect();
            let mut values: Vec<String> = (0..FEED_ROWS).map(value).collect();
            measure(frames, |i| {
                let newest = FEED_ROWS + i;
                row_label_into(newest, &mut labels[newest % FEED_ROWS]);
                value_into(newest, &mut values[newest % FEED_ROWS]);
                frame(&ctx, size, Vec::new(), |ui| {
                    let row = ui.text_style_height(&egui::TextStyle::Body);
                    egui::ScrollArea::vertical()
                        .max_height(LIST_HEIGHT)
                        .show_rows(ui, row, FEED_ROWS, |ui, rows| {
                            for r in rows {
                                let k = (newest - r) % FEED_ROWS;
                                ui.horizontal(|ui| {
                                    ui.label(labels[k].as_str());
                                    ui.add_space(WIDTH - 240.0);
                                    ui.label(values[k].as_str());
                                });
                            }
                        });
                })
            })
        }
        Scene::LiveNumbers => {
            let size = (WIDTH, NUMBERS_HEIGHT);
            let ctx = Context::default();
            let mut buf = String::new();
            measure(frames, |i| {
                frame(&ctx, size, Vec::new(), |ui| {
                    egui::Grid::new("numbers").num_columns(NUMBER_COLUMNS).show(ui, |ui| {
                        for k in 0..NUMBERS {
                            live_number(k, i + 1, &mut buf);
                            ui.label(buf.as_str());
                            if (k + 1) % NUMBER_COLUMNS == 0 {
                                ui.end_row();
                            }
                        }
                    });
                })
            })
        }
    }
}
