//! The scenes in Dear ImGui: the whole UI submitted every frame, as immediate mode does, the frame's draw data
//! generated, and its vertices and indices uploaded to the GPU, as its renderer would (see [`crate::upload`]).

use dear_imgui_rs::render::{DrawIdx, DrawVert};
use dear_imgui_rs::{BackendFlags, Condition, Context, ListClipper, Ui, WindowFlags};

use dear_imgui_rs::{DrawFlags, DrawSegmentCount};

use crate::scenes::{
    ARC_RADIUS, ARC_WIDTH, BUTTON_COLUMNS, BUTTONS, BUTTONS_HEIGHT, CARD_COLUMNS, CARDS, DASHBOARD_HEIGHT, FEED_ROWS,
    LIST_HEIGHT, LONG_ROWS, NARROW, NUMBER_COLUMNS, NUMBERS, NUMBERS_HEIGHT, ROWS, SPINNERS, SPINNERS_HEIGHT, Scene,
    WIDTH, button_label, label, live_number, row_label, row_label_into, scroll_offset, spinner, spinner_center,
    spinner_time, value, value_into,
};
use crate::upload::{self, Vertex};
use crate::{Frames, Stats, measure, measure_cold};

/// Has Dear ImGui allocate through this program's allocator (it uses `malloc` otherwise), so its allocations
/// and what it holds are counted as the other libraries' are. Each block keeps its size in front of it.
pub fn route_allocations() {
    use std::alloc::Layout;
    use std::ffi::c_void;
    const HEADER: usize = 16;
    unsafe extern "C" fn alloc(size: usize, _: *mut c_void) -> *mut c_void {
        let Ok(layout) = Layout::from_size_align(size + HEADER, HEADER) else {
            return std::ptr::null_mut();
        };
        // SAFETY: the layout isn't empty; the size is written in the header it has room for.
        unsafe {
            let p = std::alloc::alloc(layout);
            if p.is_null() {
                return std::ptr::null_mut();
            }
            p.cast::<usize>().write(size);
            p.add(HEADER).cast()
        }
    }
    unsafe extern "C" fn free(ptr: *mut c_void, _: *mut c_void) {
        if ptr.is_null() {
            return;
        }
        // SAFETY: `ptr` came from `alloc`, which put its size in the header before it.
        unsafe {
            let p = ptr.cast::<u8>().sub(HEADER);
            let size = p.cast::<usize>().read();
            std::alloc::dealloc(p, Layout::from_size_align_unchecked(size + HEADER, HEADER));
        }
    }
    // SAFETY: set before any context is made, so nothing allocated one way is freed the other.
    unsafe { dear_imgui_rs::sys::igSetAllocatorFunctions(Some(alloc), Some(free), std::ptr::null_mut()) };
}

fn context(size: [f32; 2]) -> Context {
    let mut ctx = Context::create();
    let _ = ctx.set_ini_filename(None::<String>);
    let mut flags = ctx.io().backend_flags();
    // More than 65,536 vertices in one list need draw commands with vertex offsets.
    flags.insert(BackendFlags::RENDERER_HAS_VTX_OFFSET);
    ctx.io_mut().set_backend_flags(flags);
    ctx.io_mut().set_display_size(size);
    ctx.io_mut().set_delta_time(1.0 / 60.0);
    {
        let atlas = ctx.font_atlas();
        let legacy = atlas
            .try_claim_legacy_renderer()
            .expect("a backend-free context uses the legacy font atlas");
        legacy.build();
        // Its renderer uploads the atlas it built.
        let texture = legacy.tex_data().expect("a built font atlas");
        let pixels = texture.pixels().expect("the font atlas's pixels");
        upload::texture(
            None,
            [texture.width(), texture.height()],
            texture.bytes_per_pixel() as u32,
            pixels,
        );
    }
    ctx
}

/// One frame: `content` in a window covering the display. Returns the bytes of vertices and indices.
fn frame(ctx: &mut Context, size: [f32; 2], content: impl FnOnce(&Ui)) -> u64 {
    ctx.io_mut().set_display_size(size);
    let ui = ctx.frame();
    ui.window("main")
        .position([0.0, 0.0], Condition::Always)
        .size(size, Condition::Always)
        .flags(WindowFlags::NO_DECORATION | WindowFlags::NO_SAVED_SETTINGS)
        .build(|| content(ui));
    let rendered = ctx.render_legacy();
    let data = rendered.draw_data();
    let index_bytes = data.total_idx_count() * size_of::<DrawIdx>();
    upload::stage(
        data.total_vtx_count(),
        data.draw_lists().flat_map(|l| l.vtx_buffer()).map(|d| Vertex {
            pos: d.pos,
            uv: d.uv,
            color: d.col,
        }),
        index_bytes,
        data.draw_lists().map(|l| bytemuck::cast_slice(l.idx_buffer())),
    );
    (data.total_vtx_count() * size_of::<DrawVert>() + index_bytes) as u64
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

    fn draw(&self, ui: &Ui) {
        if let Some(_table) = ui.begin_table("cards", CARD_COLUMNS) {
            for i in 0..CARDS {
                ui.table_next_column();
                let _id = ui.push_id(i);
                ui.text(&self.labels[i]);
                ui.text(&self.values[i]);
                ui.button("Open");
            }
        }
    }
}

pub fn run(scene: Scene, frames: Frames) -> Stats {
    let dash = [WIDTH, DASHBOARD_HEIGHT];
    match scene {
        Scene::InlineStartup | Scene::Effects | Scene::Stress => unreachable!("a scene for Sprig only"),
        Scene::Startup => {
            let d = Dashboard::new();
            measure_cold(frames, |_| {
                let mut ctx = context(dash);
                frame(&mut ctx, dash, |ui| d.draw(ui))
            })
        }
        Scene::Idle => {
            let d = Dashboard::new();
            let mut ctx = context(dash);
            measure(frames, |_| frame(&mut ctx, dash, |ui| d.draw(ui)))
        }
        Scene::Restyle => {
            let d = Dashboard::new();
            let mut ctx = context(dash);
            measure(frames, |i| {
                frame(&mut ctx, dash, |ui| {
                    if i % 2 == 0 {
                        ui.style_colors_dark();
                    } else {
                        ui.style_colors_light();
                    }
                    d.draw(ui);
                })
            })
        }
        Scene::Resize => {
            let d = Dashboard::new();
            let mut ctx = context(dash);
            measure(frames, |i| {
                let width = if i % 2 == 0 { NARROW } else { WIDTH };
                frame(&mut ctx, [width, DASHBOARD_HEIGHT], |ui| d.draw(ui))
            })
        }
        Scene::Hover => {
            let size = [WIDTH, BUTTONS_HEIGHT];
            let labels: Vec<String> = (0..BUTTONS).map(button_label).collect();
            let mut ctx = context(size);
            let mut centers = Vec::with_capacity(BUTTONS);
            let buttons = |ui: &Ui, centers: Option<&mut Vec<[f32; 2]>>| {
                let mut centers = centers;
                if let Some(_table) = ui.begin_table("buttons", BUTTON_COLUMNS) {
                    for l in &labels {
                        ui.table_next_column();
                        ui.button_with_size(l, [-f32::MIN_POSITIVE, 0.0]);
                        if let Some(c) = centers.as_deref_mut() {
                            let (a, b) = (ui.item_rect_min(), ui.item_rect_max());
                            c.push([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
                        }
                    }
                }
            };
            // A frame to learn where the buttons are, and one for the layout to settle.
            frame(&mut ctx, size, |ui| buttons(ui, None));
            frame(&mut ctx, size, |ui| buttons(ui, Some(&mut centers)));
            measure(frames, |i| {
                ctx.io_mut().add_mouse_pos_event(centers[i % centers.len()]);
                frame(&mut ctx, size, |ui| buttons(ui, None))
            })
        }
        Scene::Spinners => {
            let size = [WIDTH, SPINNERS_HEIGHT];
            let mut ctx = context(size);
            let color = [0.36, 0.36, 0.84, 1.0];
            measure(frames, |i| {
                let (start, sweep, dot) = spinner(spinner_time(i));
                frame(&mut ctx, size, |ui| {
                    let list = ui.get_window_draw_list();
                    for k in 0..SPINNERS {
                        let (x, y) = spinner_center(k);
                        list.path_clear();
                        list.path_arc_to(
                            [x, y],
                            ARC_RADIUS,
                            start,
                            start + sweep * std::f32::consts::TAU,
                            DrawSegmentCount::AUTO,
                        );
                        list.path_stroke(color, ARC_WIDTH, DrawFlags::NONE);
                        list.add_circle([x, y], dot, color).filled(true).build();
                    }
                })
            })
        }
        Scene::Scrolling => {
            // The list clipper submits only the rows in view, as an ImGui list this long would.
            let size = [WIDTH, LIST_HEIGHT];
            let mut ctx = context(size);
            let labels: Vec<String> = (0..ROWS).map(row_label).collect();
            let values: Vec<String> = (0..ROWS).map(value).collect();
            measure(frames, |i| {
                frame(&mut ctx, size, |ui| {
                    ui.child_window("list").size([0.0, LIST_HEIGHT]).build(ui, || {
                        ui.set_scroll_y(scroll_offset(i));
                        for k in ListClipper::new(ROWS).begin(ui).iter() {
                            ui.text(&labels[k]);
                            ui.same_line_with_pos(WIDTH - 120.0);
                            ui.text(&values[k]);
                            ui.separator();
                        }
                    });
                })
            })
        }
        Scene::LongList => {
            let size = [WIDTH, LIST_HEIGHT];
            let mut ctx = context(size);
            let mut text = String::new();
            measure(frames, |i| {
                frame(&mut ctx, size, |ui| {
                    ui.child_window("list").size([0.0, LIST_HEIGHT]).build(ui, || {
                        ui.set_scroll_y(scroll_offset(i));
                        for k in ListClipper::new(LONG_ROWS).begin(ui).iter() {
                            row_label_into(k, &mut text);
                            ui.text(&text);
                            ui.same_line_with_pos(WIDTH - 120.0);
                            value_into(k, &mut text);
                            ui.text(&text);
                            ui.separator();
                        }
                    });
                })
            })
        }
        Scene::Feed => {
            // The rows' text is kept in a ring: the new row takes the oldest's strings.
            let size = [WIDTH, LIST_HEIGHT];
            let mut ctx = context(size);
            let mut labels: Vec<String> = (0..FEED_ROWS).map(row_label).collect();
            let mut values: Vec<String> = (0..FEED_ROWS).map(value).collect();
            measure(frames, |i| {
                let newest = FEED_ROWS + i;
                row_label_into(newest, &mut labels[newest % FEED_ROWS]);
                value_into(newest, &mut values[newest % FEED_ROWS]);
                frame(&mut ctx, size, |ui| {
                    ui.child_window("list").size([0.0, LIST_HEIGHT]).build(ui, || {
                        for r in ListClipper::new(FEED_ROWS).begin(ui).iter() {
                            let k = (newest - r) % FEED_ROWS;
                            ui.text(&labels[k]);
                            ui.same_line_with_pos(WIDTH - 120.0);
                            ui.text(&values[k]);
                            ui.separator();
                        }
                    });
                })
            })
        }
        Scene::LiveNumbers => {
            let size = [WIDTH, NUMBERS_HEIGHT];
            let mut ctx = context(size);
            let mut buf = String::new();
            measure(frames, |i| {
                frame(&mut ctx, size, |ui| {
                    if let Some(_table) = ui.begin_table("numbers", NUMBER_COLUMNS) {
                        for k in 0..NUMBERS {
                            ui.table_next_column();
                            live_number(k, i + 1, &mut buf);
                            ui.text(&buf);
                        }
                    }
                })
            })
        }
    }
}
