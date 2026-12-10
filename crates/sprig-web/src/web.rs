//! The browser side: the playground page makes a [`Playground`] on its canvas with [`playground`], loads a page
//! into it, and draws a frame each time the markup, the pane or the clock changes.

use sprig::gpu::wgpu;
use sprig::{Button, Gesture, Input, KeyEvent, PadAxis, PadButton};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::{
    CPU_MAX_SIDE, Canvas, Page, Screen, drag_data, drag_json, draw_on_cpu, drawn_json, modifiers, pointer,
    screen_density,
};

/// The frames in a row the canvas may have nothing to draw into before drawing fails: a second's worth.
const MISSED_FRAMES: u32 = 60;

/// Sprig on the playground's canvas.
#[wasm_bindgen]
pub struct Playground {
    gpu: Result<Gpu, String>,
    page: Option<Page>,
    /// The last CPU drawing, RGBA, row by row.
    pixels: Vec<u8>,
    /// Fields are typed into on Sprig's on-screen keyboard, not the browser's.
    on_screen_keyboard: bool,
    density: sprig::ScreenDensity,
}

/// The message of the panic that stopped this module, if one did.
static PANIC: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// What panicked, where, if anything did: a panic stops the module, after which every call into a
/// [`Playground`] fails with wasm-bindgen's own message, so the page asks here what went wrong.
#[wasm_bindgen]
pub fn last_panic() -> Option<String> {
    PANIC.lock().ok()?.clone()
}

/// Makes a [`Playground`] that draws into `canvas` with WebGPU, or on the CPU where the browser has no WebGPU
/// (see [`Playground::renderer`]).
#[wasm_bindgen]
pub async fn playground(canvas: HtmlCanvasElement) -> Playground {
    std::panic::set_hook(Box::new(|info| {
        let message = info.to_string();
        web_sys::console::error_1(&message.as_str().into());
        if let Ok(mut last) = PANIC.lock() {
            last.get_or_insert(message);
        }
    }));
    Playground {
        gpu: Gpu::open(canvas).await,
        page: None,
        pixels: Vec::new(),
        on_screen_keyboard: false,
        density: sprig::ScreenDensity::UNKNOWN,
    }
}

#[wasm_bindgen]
impl Playground {
    /// What draws: `webgpu` into the canvas, or `wasm`, the CPU, into [`Playground::pixels`].
    pub fn renderer(&self) -> String {
        if self.gpu.is_ok() { "webgpu" } else { "wasm" }.into()
    }

    /// Why it draws on the CPU, if it does.
    pub fn cpu_reason(&self) -> Option<String> {
        self.gpu.as_ref().err().cloned()
    }

    /// Takes a new page, named `name` in diagnostics: what's drawn of the one before is let go.
    pub fn load(&mut self, name: &str, html: &str) {
        let mut page = Page::new(name, html);
        page.set_on_screen_keyboard(self.on_screen_keyboard);
        page.doc.set_screen_density(self.density);
        self.page = Some(page);
        if let Ok(gpu) = &mut self.gpu {
            gpu.screen.forget();
        }
    }

    /// Brings the page up to date at `time` seconds, laid out `width` CSS pixels wide in a pane `height` tall,
    /// and draws it at `scale` device pixels per CSS pixel. Returns what it drew, as JSON (see
    /// [`drawn_json`]): with WebGPU it's in the canvas, sized to it, and on the CPU in [`Playground::pixels`].
    pub fn draw(&mut self, width: f32, height: f32, scale: f32, time: f64) -> Result<String, String> {
        let page = self.page.as_mut().ok_or("no page loaded")?;
        let start = now();
        let damage = page.update(width, height, time);
        let mut changed = !matches!(damage, sprig::Damage::None);
        let size = page.doc.current().map_or((width, height), |f| f.layout.size);
        let layout_ms = now() - start;
        let start = now();
        let (canvas, renderer) = match &mut self.gpu {
            Ok(gpu) => {
                let canvas = Canvas::new(width, size, height, scale, gpu.max_side);
                gpu.screen.upload(&gpu.device, &gpu.queue, page, damage, canvas.scale);
                gpu.present(&canvas)?;
                (canvas, "webgpu")
            }
            Err(_) => {
                let canvas = Canvas::new(width, size, height, scale, CPU_MAX_SIDE);
                changed |= page.cpu_behind(&damage, canvas.scale);
                // A frame that changed nothing leaves the last pixels as they are, for the page not to copy them.
                if changed && let Some(image) = draw_on_cpu(page, &canvas, &damage) {
                    self.pixels.clone_from(&image.pixels);
                }
                (canvas, "wasm")
            }
        };
        let draw_ms = now() - start;
        Ok(drawn_json(&canvas, renderer, changed, layout_ms, draw_ms, page))
    }

    /// The last CPU drawing, RGBA, row by row.
    pub fn pixels(&self) -> Vec<u8> {
        self.pixels.clone()
    }

    /// Types into fields on Sprig's on-screen keyboard (`true`) or the browser's.
    pub fn set_on_screen_keyboard(&mut self, on: bool) {
        self.on_screen_keyboard = on;
        if let Some(page) = &mut self.page {
            page.set_on_screen_keyboard(on);
        }
    }

    /// Says how many CSS pixels make an inch on the screen, and how sure that is: `measured`, `guessed` or
    /// anything else for unknown (see [`screen_density`]). Drags and taps go by inches on the glass.
    pub fn set_screen_density(&mut self, css_px_per_inch: f32, source: &str) {
        self.density = screen_density(css_px_per_inch, source);
        if let Some(page) = &mut self.page {
            page.doc.set_screen_density(self.density);
        }
    }

    /// Hands the page an input of user `user`'s, and says what it did (see [`Page::input`]).
    fn input(&mut self, user: u8, input: Input<'_>) -> Result<String, String> {
        Ok(self.page.as_mut().ok_or("no page loaded")?.input(user, input))
    }

    /// A pointer event, on the page in CSS pixels: `phase` is `move`, `down`, `up`, `leave` or `cancel`, and
    /// `button` the event's `button` (0 primary, 1 middle, 2 secondary, 3 back, 4 forward).
    #[allow(clippy::too_many_arguments)]
    pub fn pointer(
        &mut self,
        user: u8,
        phase: &str,
        kind: &str,
        id: f64,
        x: f32,
        y: f32,
        button: i32,
        buttons: u32,
        pressure: f32,
        tilt_x: f32,
        tilt_y: f32,
        twist: f32,
        width: f32,
        height: f32,
        seconds: f64,
    ) -> Result<String, String> {
        // A pen's eraser end has the eraser button (32) down, or is the button that changed (5).
        let eraser = buttons & 32 != 0 || button == 5;
        let p = pointer(
            kind,
            eraser,
            id as u64,
            (x, y),
            pressure,
            (tilt_x, tilt_y),
            twist,
            (width, height),
            seconds,
        );
        let button = match button {
            1 => Button::Middle,
            2 => Button::Secondary,
            3 => Button::Back,
            4 => Button::Forward,
            _ => Button::Primary,
        };
        let input = match phase {
            "down" => Input::PointerDown { pointer: p, button },
            "up" => Input::PointerUp { pointer: p, button },
            "leave" => Input::PointerLeave(p),
            "cancel" => Input::PointerCancel(p),
            _ => Input::PointerMove(p),
        };
        self.input(user, input)
    }

    /// The wheel, in CSS pixels, positive down and right.
    pub fn wheel(&mut self, user: u8, dx: f32, dy: f32) -> Result<String, String> {
        self.input(user, Input::Wheel { dx, dy })
    }

    /// A trackpad's pinch (which the browser sends as the wheel with Control) or pan, about a point on the page.
    pub fn gesture(&mut self, user: u8, x: f32, y: f32, dx: f32, dy: f32, scale: f32) -> Result<String, String> {
        self.input(
            user,
            Input::Gesture(Gesture::at(x, y).with_pan(dx, dy).with_scale(scale)),
        )
    }

    /// A key as the browser's `KeyboardEvent` has it, with its modifiers as bits (see [`modifiers`]).
    pub fn key(
        &mut self,
        user: u8,
        key: &str,
        code: &str,
        down: bool,
        mods: u32,
        repeat: bool,
    ) -> Result<String, String> {
        let event = if down {
            KeyEvent::down(key, code)
        } else {
            KeyEvent::up(key, code)
        };
        self.input(user, Input::Key(event.with_mods(modifiers(mods)).repeated(repeat)))
    }

    /// Text typed, pasted or committed by an input method.
    pub fn text(&mut self, user: u8, text: &str) -> Result<String, String> {
        self.input(user, Input::Text(text))
    }

    /// An input method's composition so far, and the bytes of it its cursor selects (`start` below 0: none).
    pub fn compose(&mut self, user: u8, text: &str, start: i32, end: i32) -> Result<String, String> {
        let cursor = (start >= 0).then(|| (start as usize, end.max(start) as usize));
        self.input(user, Input::Compose { text, cursor })
    }

    /// A gamepad's button by its index in the browser's standard mapping, going down or up.
    pub fn pad_button(&mut self, user: u8, index: usize, down: bool) -> Result<String, String> {
        let Some(button) = PadButton::standard(index) else {
            return Ok(String::new());
        };
        self.input(user, Input::Pad { button, down })
    }

    /// A gamepad's stick axis by its index in the browser's standard mapping, from -1 to 1.
    pub fn pad_axis(&mut self, user: u8, index: usize, value: f32) -> Result<String, String> {
        let Some(axis) = PadAxis::standard(index) else {
            return Ok(String::new());
        };
        self.input(user, Input::Axis { axis, value })
    }

    /// A drag of the browser's over the canvas, on the page in CSS pixels: `phase` is `enter`, `over`, `leave`
    /// or `drop`, and `items` what it carries, as [`drag_data`] reads it (at `enter`, and at `drop` with the
    /// files' names; empty otherwise). The answer's `taken` says whether a drop target there takes it, for
    /// `dropEffect`.
    pub fn drag(&mut self, user: u8, phase: &str, x: f32, y: f32, items: &str) -> Result<String, String> {
        let data = drag_data(items);
        let input = match phase {
            "enter" => Input::DragEnter { data: &data, x, y },
            "leave" => Input::DragLeave,
            "drop" => Input::Drop {
                data: (!items.is_empty()).then_some(&data),
                x,
                y,
            },
            _ => Input::DragOver { x, y },
        };
        self.input(user, input)
    }

    /// What user `user` dropped since the last frame, as JSON: its items (`kind`, `type`, `name`, `value`), or
    /// `null`.
    pub fn dropped(&self, user: u8) -> String {
        let user = sprig::User::new(user).unwrap_or(sprig::User::FIRST);
        let dropped = self.page.as_ref().and_then(|p| p.doc.dropped(user));
        dropped.map_or_else(|| "null".into(), |(_, data)| drag_json(data))
    }

    /// The canvas lost the keyboard: presses let go unclicked.
    pub fn blur(&mut self, user: u8) -> Result<String, String> {
        self.input(user, Input::Blur)
    }

    /// A value a system prompt or a form of the browser's gave a field user `user` types into, submitted or not.
    pub fn commit_text(&mut self, user: u8, value: &str, submit: bool) -> Result<String, String> {
        let page = self.page.as_mut().ok_or("no page loaded")?;
        let user = sprig::User::new(user).unwrap_or(sprig::User::FIRST);
        let outcome = page.doc.commit_text(user, value, submit);
        let r = sprig::Response::key(outcome);
        Ok(crate::response_json(&page.doc, user, &r))
    }

    /// What was last copied or cut, for the clipboard.
    pub fn copied(&self) -> String {
        self.page
            .as_ref()
            .map_or_else(String::new, |p| p.doc.copied().to_string())
    }
}

/// Milliseconds on the page's clock.
fn now() -> f64 {
    web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now())
}

struct Gpu {
    canvas: HtmlCanvasElement,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// The format Sprig draws in: the surface's, without sRGB encoding.
    view_format: wgpu::TextureFormat,
    screen: Screen,
    /// The largest canvas side the device draws.
    max_side: u32,
    /// The frames in a row the canvas had nothing to draw into: a few are skipped (a phone's browser busy with a
    /// gesture of its own, the canvas resized under it), a run of them is an error.
    missed: u32,
}

impl Gpu {
    async fn open(canvas: HtmlCanvasElement) -> Result<Gpu, String> {
        if !wgpu::util::is_browser_webgpu_supported().await {
            return Err("this browser has no WebGPU".into());
        }
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::BROWSER_WEBGPU;
        let instance = wgpu::Instance::new(desc);
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
            .map_err(|e| format!("no WebGPU canvas: {e}"))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("no GPU adapter: {e}"))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("sprig"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|e| format!("no GPU device: {e}"))?;
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .or_else(|| caps.formats.first().copied())
            .ok_or("the canvas has no formats")?;
        let view_format = format.remove_srgb_suffix();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: canvas.width().max(1),
            height: canvas.height().max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            // Where the page leaves its canvas see-through, the checks behind it show.
            alpha_mode: if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
                wgpu::CompositeAlphaMode::PreMultiplied
            } else {
                caps.alpha_modes
                    .first()
                    .copied()
                    .unwrap_or(wgpu::CompositeAlphaMode::Auto)
            },
            view_formats: if view_format == format {
                Vec::new()
            } else {
                vec![view_format]
            },
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);
        let screen = Screen::new(&device, view_format);
        let max_side = device.limits().max_texture_dimension_2d;
        Ok(Gpu {
            canvas,
            surface,
            device,
            queue,
            config,
            view_format,
            screen,
            max_side,
            missed: 0,
        })
    }

    /// Sizes the canvas to `canvas` and draws what's uploaded into it.
    fn present(&mut self, canvas: &Canvas) -> Result<(), String> {
        let size = (canvas.width, canvas.height);
        if size != (self.config.width, self.config.height) {
            self.canvas.set_width(size.0);
            self.canvas.set_height(size.1);
            (self.config.width, self.config.height) = size;
            self.surface.configure(&self.device, &self.config);
        }
        self.screen.renderer.set_view(size, (0.0, 0.0));
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            // Configured again, it's tried once more.
            _ => {
                self.surface.configure(&self.device, &self.config);
                match self.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
                    _ => {
                        self.missed += 1;
                        if self.missed < MISSED_FRAMES {
                            return Ok(());
                        }
                        return Err("the canvas has nothing to draw into".into());
                    }
                }
            }
        };
        self.missed = 0;
        let target = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.view_format),
            ..Default::default()
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.screen.renderer.render(&mut encoder, &target);
        self.queue.submit([encoder.finish()]);
        self.queue.present(texture);
        Ok(())
    }
}
