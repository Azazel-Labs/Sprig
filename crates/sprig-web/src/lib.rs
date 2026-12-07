//! The playground's renderer for the web, built with wasm-bindgen for `wasm32-unknown-unknown`. It keeps one
//! page between frames and brings it up to date with what changed, as a game or an app keeps its UI: a frame of
//! a playing animation moves the clock, and only what that repaints is uploaded and drawn. Sprig's GPU renderer
//! draws it into the page's canvas with WebGPU where the browser has it; elsewhere it's drawn on the CPU.
//!
//! The browser side is in `web` (wasm32 only). What's here builds anywhere, and is what the tests run: the page
//! kept between frames ([`Page`]), the display list kept on the GPU ([`Screen`]), and the size drawn at
//! ([`Canvas`]).

use std::ops::Range;

use sprig::gpu::{Renderer, wgpu};
use sprig::{Damage, DisplayList, Document, Viewport};

#[path = "../../sprig-cli/src/samples.rs"]
#[allow(dead_code)]
mod samples;

#[cfg(target_arch = "wasm32")]
mod web;

/// The largest image side the CPU draws, in device pixels.
pub const CPU_MAX_SIDE: u32 = 8192;

/// A page kept between frames.
pub struct Page {
    pub doc: Document,
    /// What it was drawn on the CPU as last, at what scale: drawn again where it changed.
    cpu: sprig::paint::cpu::Renderer,
    cpu_scale: f32,
}

impl Page {
    /// Parses `html`, with the style sheets and animations it links to from the playground's samples.
    pub fn new(name: &str, html: &str) -> Page {
        let mut doc = Document::from_html(name, html);
        doc.load_links_with(|href| samples::file(href).map(|css| (href.to_string(), css.to_string())));
        doc.load_animations_with(|src| samples::file(src).map(str::to_string));
        Page {
            doc,
            cpu: sprig::paint::cpu::Renderer::new(),
            cpu_scale: 0.0,
        }
    }

    /// Brings the page up to date at `time` seconds into its animations, laid out `width` CSS pixels wide in a
    /// pane `height` tall (the page as tall as it is), and returns what changed in its display list.
    pub fn update(&mut self, width: f32, height: f32, time: f64) -> Damage {
        self.doc.set_time(time);
        self.doc.update(Viewport {
            width,
            height,
            auto_height: true,
        })
    }

    /// The page's diagnostics and the live frame's, as JSON on one line.
    pub fn diagnostics_json(&self) -> String {
        let mut diagnostics = self.doc.diagnostics();
        if let Some(frame) = self.doc.current() {
            diagnostics.extend(frame.diagnostics.iter().cloned());
        }
        // On one line: the list puts each diagnostic on its own, and strings in it never hold a raw newline.
        self.doc.render_diagnostics_json(&diagnostics).replace('\n', "")
    }

    /// Whether an animation or transition is running, so the next frame differs.
    pub fn is_animating(&self) -> bool {
        self.doc.is_animating()
    }
}

/// The size a page is drawn at, in device pixels, and the scale it's drawn at.
#[derive(Clone, Debug, PartialEq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    /// Why it's smaller than asked, if it is.
    pub notes: Vec<String>,
}

impl Canvas {
    /// The canvas for a page `page` CSS pixels in size (as laid out `width` wide) in a pane `pane_height` tall,
    /// at `scale` device pixels per CSS pixel, with no side over `max_side`. A short page still fills the pane, as
    /// a browser window does; a tall one is cut off.
    pub fn new(width: f32, page: (f32, f32), pane_height: f32, scale: f32, max_side: u32) -> Canvas {
        let mut notes = Vec::new();
        let max = max_side as f32;
        let mut s = scale;
        if width * s > max {
            s = max / width;
            notes.push(format!(
                "drawn at {s:.2} device pixels per CSS pixel, not {scale}: the image can be at most {max_side} pixels wide"
            ));
        }
        let mut height = page.1.max(pane_height) * s;
        if height > max {
            notes.push(format!(
                "the page is {:.0} CSS pixels tall: only the top {:.0} are drawn",
                page.1,
                max / s
            ));
            height = max;
        }
        Canvas {
            width: ((width * s).round() as u32).clamp(1, max_side),
            height: (height.round() as u32).clamp(1, max_side),
            scale: s,
            notes,
        }
    }
}

/// What the GPU draws: the renderer, and the display list on it (in device pixels) with the scale it was made
/// at, kept between frames as the native window keeps them.
pub struct Screen {
    pub renderer: Renderer,
    list: Option<(DisplayList, f32)>,
}

impl Screen {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Screen {
        Screen {
            renderer: Renderer::new(device, format),
            list: None,
        }
    }

    /// Lets go of what's on the GPU: a new page is coming.
    pub fn forget(&mut self) {
        self.list = None;
        self.renderer.forget_glyphs();
    }

    /// Uploads what `damage` says changed of `page`'s live frame, drawn at `scale`: nothing when nothing did
    /// (running transitions move with the clock), the changed commands after a paint-only change, the whole list
    /// otherwise.
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, page: &mut Page, damage: Damage, scale: f32) {
        let doc = &mut page.doc;
        let Some(frame) = doc.current() else { return };
        let mut back: Option<Vec<Range<usize>>> = None;
        match (damage, &mut self.list) {
            (Damage::None, Some((_, s))) if *s == scale => self.renderer.set_time(frame.display_list.time),
            (Damage::Paint(ranges), Some((list, s))) if *s == scale => {
                list.patch_scaled(&frame.display_list, &ranges, scale);
                self.renderer.patch(device, queue, list, &ranges, doc.engine_mut());
                back = Some(ranges);
            }
            (damage, _) => {
                let list = frame.display_list.scaled(scale);
                self.renderer.prepare(device, queue, &list, doc.engine_mut());
                self.list = Some((list, scale));
                if let Damage::Paint(ranges) = damage {
                    back = Some(ranges);
                }
            }
        }
        if let Some(ranges) = back {
            doc.give_back(ranges);
        }
    }
}

/// What a drawing is, as JSON on one line, for the playground's status line and problems list: the canvas, the
/// renderer that drew it (`webgpu`, or `wasm` for the CPU), how long the update (`layout_ms`) and the drawing took, whether it
/// animates, and the diagnostics.
pub fn drawn_json(canvas: &Canvas, renderer: &str, layout_ms: f64, draw_ms: f64, page: &Page) -> String {
    let notes: Vec<String> = canvas.notes.iter().map(|n| samples::json_string(n)).collect();
    format!(
        "{{\"width\":{},\"height\":{},\"scale\":{},\"renderer\":\"{renderer}\",\"layout_ms\":{layout_ms:.3},\
         \"draw_ms\":{draw_ms:.3},\"animating\":{},\"notes\":[{}],\"diagnostics\":{}}}",
        canvas.width,
        canvas.height,
        canvas.scale,
        page.is_animating(),
        notes.join(","),
        page.diagnostics_json()
    )
}

/// Draws `page`'s live frame on the CPU on `canvas`: `None` before its first update. `damage` is what its last
/// update changed: what it drew before is drawn again only where that was or is now.
pub fn draw_on_cpu<'a>(page: &'a mut Page, canvas: &Canvas, damage: &Damage) -> Option<&'a sprig::Image> {
    let mut list = page.doc.current()?.display_list.scaled(canvas.scale);
    list.size = (canvas.width as f32, canvas.height as f32);
    let changed = match damage {
        _ if canvas.scale != page.cpu_scale => None,
        Damage::None => Some(&[][..]),
        Damage::Paint(ranges) => Some(&ranges[..]),
        Damage::Full => None,
    };
    page.cpu_scale = canvas.scale;
    Some(page.cpu.render(&list, page.doc.engine_mut(), changed))
}

#[cfg(test)]
mod tests;
