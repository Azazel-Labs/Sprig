//! A page: a Sprig document opened from Godot's files, updated each frame and drawn on the GPU (with
//! [`Gpu`]) or by Sprig's CPU renderer into an [`ImageTexture`].

use godot::classes::image::Format;
use godot::classes::{FileAccess, Image, ImageTexture, Texture2D};
use godot::prelude::*;
use sprig::{Damage, Document, ScreenDensity, Viewport};

use crate::gpu::Gpu;
use crate::input::GodotClipboard;
use crate::sync::Synced;

/// How a page is drawn.
enum Renderer {
    Gpu {
        // Boxed: both are much bigger than the CPU variant.
        synced: Box<Synced>,
        gpu: Box<Gpu>,
    },
    Cpu {
        texture: Option<Gd<ImageTexture>>,
        stale: bool,
    },
}

pub struct Page {
    pub doc: Document,
    renderer: Renderer,
    /// The size drawn last, in device pixels, and the device pixels per CSS pixel.
    size: (u32, u32),
    scale: f32,
    /// The kind of damage the last frame's update had: "none", "paint", "splice" or "full".
    pub damage: &'static str,
}

impl Page {
    /// Opens the HTML file at `path` (`res://` or a file path) with its style sheets, images and animations,
    /// to draw on the GPU when `gpu` is on and the device has a RenderingDevice, else on the CPU.
    pub fn open(path: &str, gpu: bool) -> Result<Page, String> {
        let doc = open_document(path)?;
        let renderer = match gpu.then(Gpu::new) {
            Some(Ok(gpu)) => Renderer::Gpu {
                synced: Box::new(Synced::new(gpu.max_texture())),
                gpu: Box::new(gpu),
            },
            Some(Err(e)) => {
                godot_warn!("Sprig draws on the CPU instead: {e}");
                Renderer::Cpu {
                    texture: None,
                    stale: true,
                }
            }
            None => Renderer::Cpu {
                texture: None,
                stale: true,
            },
        };
        Ok(Page {
            doc,
            renderer,
            size: (0, 0),
            scale: 1.0,
            damage: "none",
        })
    }

    /// Whether it draws on the GPU (its texture is premultiplied) rather than the CPU (straight alpha).
    pub fn on_gpu(&self) -> bool {
        matches!(self.renderer, Renderer::Gpu { .. })
    }

    /// The GPU backend, when it draws on the GPU.
    pub fn gpu(&mut self) -> Option<&mut Gpu> {
        match &mut self.renderer {
            Renderer::Gpu { gpu, .. } => Some(gpu),
            Renderer::Cpu { .. } => None,
        }
    }

    /// Brings the page up to `time` seconds on its clock, lays it out `size` device pixels big at `scale`
    /// device pixels per CSS pixel, and draws it.
    pub fn frame(&mut self, size: (u32, u32), scale: f32, time: f64) {
        let size = (size.0.max(1), size.1.max(1));
        self.doc.set_time(time);
        let damage = self.doc.update(Viewport {
            width: size.0 as f32 / scale,
            height: size.1 as f32 / scale,
            auto_height: false,
        });
        match &mut self.renderer {
            Renderer::Gpu { synced, gpu } => {
                synced.sync(&mut self.doc, &damage, scale, size);
                gpu.render(&mut synced.core, size);
            }
            Renderer::Cpu { texture, stale } => {
                let resized = self.size != size || self.scale != scale;
                if *stale || resized || damage != Damage::None {
                    *stale = false;
                    if let Some(image) = cpu_image(&mut self.doc, scale) {
                        draw_image(texture, &image);
                    }
                }
            }
        }
        self.damage = match damage {
            Damage::None => "none",
            Damage::Paint(_) => "paint",
            Damage::Splice(_) => "splice",
            Damage::Full => "full",
        };
        self.doc.give_back_damage(damage);
        self.size = size;
        self.scale = scale;
    }

    /// The page drawn by Sprig's CPU renderer at `scale`: straight-alpha RGBA, the size of its display list.
    pub fn cpu_image(&mut self, scale: f32) -> Option<sprig::Image> {
        cpu_image(&mut self.doc, scale)
    }

    /// The texture that shows the page.
    pub fn texture(&self) -> Option<Gd<Texture2D>> {
        match &self.renderer {
            Renderer::Gpu { gpu, .. } => Some(gpu.texture.clone().upcast()),
            Renderer::Cpu { texture, .. } => texture.clone().map(Gd::upcast),
        }
    }
}

fn cpu_image(doc: &mut Document, scale: f32) -> Option<sprig::Image> {
    let (frame, engine) = doc.current_with_engine()?;
    Some(sprig::paint::cpu::render(&frame.display_list.scaled(scale), engine))
}

/// Puts a CPU image into `texture`, making it the first time or when the size changed.
fn draw_image(texture: &mut Option<Gd<ImageTexture>>, image: &sprig::Image) {
    let data = PackedByteArray::from(&image.pixels[..]);
    let (w, h) = (image.width as i32, image.height as i32);
    let Some(img) = Image::create_from_data(w, h, false, Format::RGBA8, &data) else {
        return;
    };
    match texture {
        Some(t) if t.get_width() == w && t.get_height() == h => t.update(&img),
        _ => *texture = ImageTexture::create_from_image(&img),
    }
}

/// Replaces the text of `node`, a text node or an element's first text child, as the C API's
/// `sprig_document_set_text` does: false when it has none, or the text is the same.
pub fn set_text(doc: &mut Document, node: sprig::NodeId, text: &str) -> bool {
    let tree = doc.tree();
    let is_text = |n: sprig::NodeId| tree.get(n).is_some_and(|x| x.text().is_some());
    let target = if is_text(node) {
        Some(node)
    } else {
        tree.children(node).find(|&c| is_text(c))
    };
    target.is_some_and(|t| doc.set_text(t, text))
}

/// The document of the HTML file at `path`, with what it links to read from beside it.
pub fn open_document(path: &str) -> Result<Document, String> {
    let html = read_text(path)?;
    let mut doc = Document::from_html(path, &html);
    let dir = path.rfind('/').map_or("", |i| &path[..=i]).to_owned();
    let near = |href: &str| {
        if href.contains("://") || href.starts_with('/') {
            href.to_owned()
        } else {
            format!("{dir}{href}")
        }
    };
    doc.load_links_with(|href| {
        let at = near(href);
        read_text(&at).map(|css| (at, css))
    });
    doc.load_images_with(|src| read_bytes(&near(src)));
    doc.load_animations_with(|src| read_text(&near(src)));
    doc.set_clipboard(Some(Box::new(GodotClipboard)));
    // Godot's DPI is the system's guess, as Sprig's density API calls it.
    let dpi = godot::classes::DisplayServer::singleton().screen_get_dpi();
    if dpi > 0 {
        doc.set_screen_density(ScreenDensity::guessed(dpi as f32));
    }
    Ok(doc)
}

fn read_bytes(path: &str) -> Result<Vec<u8>, String> {
    if !FileAccess::file_exists(path) {
        return Err(format!("no file at {path}"));
    }
    Ok(FileAccess::get_file_as_bytes(path).to_vec())
}

fn read_text(path: &str) -> Result<String, String> {
    String::from_utf8(read_bytes(path)?).map_err(|_| format!("{path} isn't UTF-8"))
}
