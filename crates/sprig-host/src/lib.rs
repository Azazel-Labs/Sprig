//! A window for a Sprig page, drawn on the GPU and reloaded live.
//!
//! [`run`] opens a page in a window. When the page or a style sheet it links to changes on disk, it's read
//! again and the window shows the new version; if the new version has errors, they're printed and the
//! window keeps showing the last version that had none. The window draws only when something changed:
//! a reload, a resize, a scroll (one uniform write, no new upload), or the pointer moving onto another
//! element. `:hover` and `:active` follow the mouse, and a change that only repaints (a hover color) costs a
//! restyle of the elements involved and a rewrite of their GPU instances, not a new frame.
//!
//! Tab and Shift+Tab move the focus, the arrow keys move it by direction once something's focused (and scroll
//! the page otherwise), and a click focuses what it lands on. Enter, Space let go or a click activates the
//! focused button or link; the window prints which. Typing goes into the focused text field, with the arrow
//! keys, Home, End, Backspace, Delete and Ctrl+A editing it; with [`Options::on_screen_keyboard`], Enter or a
//! click on a field opens Sprig's on-screen keyboard instead. Escape leaves a field, or else closes the window.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use sprig_document::{
    Damage, DisplayList, Document, Key as NavKey, KeyOutcome, KeyboardMode, NodeId, Severity, User, Viewport,
};
use sprig_wgpu::{Renderer, block_on, wgpu};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState as Press, KeyEvent, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

/// How often the page's files are checked for changes.
const POLL: Duration = Duration::from_millis(100);
/// CSS pixels per mouse-wheel line.
const LINE: f32 = 40.0;

/// How to open the window.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// The window's initial inner size, in CSS pixels.
    pub size: (f32, f32),
    /// Look for font families among the installed fonts (see [`Document::set_system_fonts`]).
    pub system_fonts: bool,
    /// Type into text fields on Sprig's on-screen keyboard (see [`KeyboardMode::OnScreen`]).
    pub on_screen_keyboard: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            size: (1000.0, 750.0),
            system_fonts: false,
            on_screen_keyboard: false,
        }
    }
}

/// Sets a newly read document up as the options say.
fn configure(doc: &mut Document, options: &Options) {
    doc.set_system_fonts(options.system_fonts);
    if options.on_screen_keyboard {
        doc.set_keyboard_mode(User::FIRST, KeyboardMode::OnScreen);
    }
}

/// Opens `page` in a window and runs until it's closed.
pub fn run(page: &Path, options: Options) -> Result<(), String> {
    let mut doc = Document::open(page).map_err(|e| format!("can't read {}: {e}", page.display()))?;
    configure(&mut doc, &options);
    report(&doc, page, "opened");
    let mut app = App {
        page: page.to_path_buf(),
        options,
        watched: watch_list(page, &doc),
        doc,
        gfx: None,
        scroll: 0.0,
        page_height: 0.0,
        error: None,
        list: None,
        printed: 0,
        cursor: None,
        hovered: None,
        pressed: false,
        press_target: None,
        modifiers: ModifiersState::empty(),
        started: Instant::now(),
    };
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    match app.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Prints a document's diagnostics, and returns how many are errors.
fn report(doc: &Document, page: &Path, what: &str) -> usize {
    let diagnostics = doc.diagnostics();
    let errors = diagnostics.iter().filter(|d| d.severity == Severity::Error).count();
    eprint!("{}", doc.render_diagnostics(&diagnostics));
    let warnings = diagnostics.len() - errors;
    eprintln!(
        "{what} {}: {errors} error{}, {warnings} warning{}",
        page.display(),
        if errors == 1 { "" } else { "s" },
        if warnings == 1 { "" } else { "s" },
    );
    errors
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn watch_list(page: &Path, doc: &Document) -> Vec<(PathBuf, Option<SystemTime>)> {
    std::iter::once(page.to_path_buf())
        .chain(doc.linked_files().iter().cloned())
        .map(|p| {
            let t = modified(&p);
            (p, t)
        })
        .collect()
}

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// The format Sprig draws in: the surface's, without sRGB encoding.
    view_format: wgpu::TextureFormat,
    renderer: Renderer,
}

struct App {
    page: PathBuf,
    options: Options,
    doc: Document,
    watched: Vec<(PathBuf, Option<SystemTime>)>,
    gfx: Option<Gfx>,
    /// How far the page is scrolled, in CSS pixels.
    scroll: f32,
    /// The laid-out page's height, in CSS pixels.
    page_height: f32,
    error: Option<String>,
    /// The display list on the GPU, in device pixels, and the scale it was made at.
    list: Option<(DisplayList, f32)>,
    /// How many of the frame's style diagnostics were printed.
    printed: usize,
    /// The pointer, in window pixels, while it's over the window.
    cursor: Option<(f32, f32)>,
    /// The element under the pointer.
    hovered: Option<NodeId>,
    /// Whether the left button is down (`:active`).
    pressed: bool,
    /// What the left button went down on, to activate if it comes up there too.
    press_target: Option<NodeId>,
    /// The modifier keys held (Shift+Tab moves the focus back).
    modifiers: ModifiersState,
    /// When the page's animations started: when it was opened or last reloaded.
    started: Instant,
}

impl App {
    fn open_window(&mut self, event_loop: &ActiveEventLoop) -> Result<Gfx, String> {
        let name = self
            .page
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let attrs = Window::default_attributes()
            .with_title(format!("{name} - Sprig"))
            .with_inner_size(LogicalSize::new(self.options.size.0, self.options.size.1));
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("sprig"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| format!("no GPU device: {e}"))?;
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .or_else(|| caps.formats.first().copied())
            .ok_or("the window's surface has no formats")?;
        let view_format = format.remove_srgb_suffix();
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: if view_format == format {
                Vec::new()
            } else {
                vec![view_format]
            },
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);
        let renderer = Renderer::new(&device, view_format);
        Ok(Gfx {
            window,
            surface,
            device,
            queue,
            config,
            view_format,
            renderer,
        })
    }

    /// Reads the page again if any of its files changed.
    fn poll_files(&mut self) {
        let changed = self.watched.iter().any(|(p, t)| modified(p) != *t);
        if !changed {
            return;
        }
        match Document::open(&self.page) {
            Ok(mut doc) => {
                configure(&mut doc, &self.options);
                let errors = report(&doc, &self.page, "reloaded");
                // Watch what the new version links to, so fixing an error is noticed too.
                self.watched = watch_list(&self.page, &doc);
                if errors == 0 {
                    self.doc = doc;
                    self.list = None;
                    self.printed = 0;
                    self.hovered = None;
                    self.pressed = false;
                    self.started = Instant::now();
                    if let Some(g) = &self.gfx {
                        g.window.request_redraw();
                    }
                } else {
                    eprintln!("still showing the last version without errors");
                }
            }
            Err(e) => {
                // Editors often replace a file by deleting and renaming; the next poll sees the new one.
                eprintln!("can't read {}: {e}", self.page.display());
                for (p, t) in &mut self.watched {
                    *t = modified(p);
                }
            }
        }
    }

    /// Brings the frame up to date for the window's current size and uploads what changed: nothing when nothing
    /// did, the changed instances after a paint-only change, the whole list otherwise.
    fn prepare(&mut self) {
        let Some(g) = &mut self.gfx else { return };
        let scale = g.window.scale_factor() as f32;
        let (w, h) = (g.config.width as f32 / scale, g.config.height as f32 / scale);
        let damage = self.doc.update(Viewport {
            width: w,
            height: h,
            auto_height: true,
        });
        let frame = self.doc.current().expect("a frame after an update");
        for d in &frame.diagnostics[self.printed..] {
            eprint!("{}", self.doc.render_diagnostics(std::slice::from_ref(d)));
        }
        self.printed = frame.diagnostics.len();
        self.page_height = frame.layout.size.1;
        match (damage, &mut self.list) {
            // Running transitions move with the clock alone.
            (Damage::None, Some((_, s))) if *s == scale => {
                g.renderer.set_time(frame.display_list.time);
                return;
            }
            (Damage::Paint(ranges), Some((list, s))) if *s == scale => {
                list.patch_scaled(&frame.display_list, &ranges, scale);
                g.renderer
                    .patch(&g.device, &g.queue, list, &ranges, self.doc.engine_mut());
                self.doc.give_back(ranges);
            }
            _ => {
                let list = frame.display_list.scaled(scale);
                g.renderer.prepare(&g.device, &g.queue, &list, self.doc.engine_mut());
                self.list = Some((list, scale));
            }
        }
        self.clamp_scroll();
    }

    /// Moves `:hover` to the element under the pointer, if that changed.
    fn hover(&mut self) {
        let Some(g) = &self.gfx else { return };
        let scale = g.window.scale_factor() as f32;
        let target = self
            .cursor
            .and_then(|(x, y)| self.doc.hit_test(x / scale, y / scale + self.scroll));
        if target == self.hovered {
            return;
        }
        g.window.request_redraw();
        self.doc.set_hovered(User::FIRST, target);
        if self.pressed {
            self.doc.set_pressed(User::FIRST, target);
        }
        self.hovered = target;
    }

    /// A key going down or up: one that moves the focus or acts on it, or edits the focused text field; or else
    /// what it types, into the field.
    fn key(&mut self, event: &KeyEvent, event_loop: &ActiveEventLoop) {
        let down = event.state == Press::Pressed;
        let ctrl = self.modifiers.control_key();
        let key = match &event.logical_key {
            Key::Named(named) => match named {
                NamedKey::Tab => Some(NavKey::Tab),
                NamedKey::Enter => Some(NavKey::Enter),
                NamedKey::Space => Some(NavKey::Space),
                NamedKey::ArrowUp => Some(NavKey::Up),
                NamedKey::ArrowDown => Some(NavKey::Down),
                NamedKey::ArrowLeft => Some(NavKey::Left),
                NamedKey::ArrowRight => Some(NavKey::Right),
                NamedKey::Backspace => Some(NavKey::Backspace),
                NamedKey::Delete => Some(NavKey::Delete),
                NamedKey::Home => Some(NavKey::Home),
                NamedKey::End => Some(NavKey::End),
                NamedKey::Escape => Some(NavKey::Escape),
                _ => None,
            },
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("a") => Some(NavKey::SelectAll),
            _ => None,
        };
        let outcome = match key {
            Some(k) if down => self.doc.key_down(User::FIRST, k, self.modifiers.shift_key()),
            Some(k) => self.doc.key_up(User::FIRST, k),
            None => KeyOutcome::Ignored,
        };
        if down && outcome == KeyOutcome::Ignored {
            if key == Some(NavKey::Escape) {
                // Out of a field, or else out of the window.
                if self.doc.editing(User::FIRST).is_none() {
                    event_loop.exit();
                    return;
                }
                self.doc.focus(User::FIRST, None, sprig_document::FocusFrom::Keyboard);
            } else if let Some(text) = event.text.as_ref().filter(|_| !ctrl)
                && self.doc.insert_text(User::FIRST, text)
                && let Some(n) = self.doc.editing(User::FIRST)
            {
                self.outcome(KeyOutcome::Edited(n));
            }
            if let Some(g) = &self.gfx {
                g.window.request_redraw();
            }
        }
        if let Some(key) = key {
            self.outcome_of(key, down, outcome);
        }
    }

    /// Prints what a key or click did that's the host's to act on.
    fn outcome(&self, outcome: KeyOutcome) {
        match outcome {
            KeyOutcome::Activated(n) => println!("activated {}", self.doc.selector(n)),
            KeyOutcome::Edited(n) => println!("edited {}: {:?}", self.doc.selector(n), self.doc.value(n).unwrap_or("")),
            KeyOutcome::Submitted(n) => println!(
                "submitted {}: {:?}",
                self.doc.selector(n),
                self.doc.value(n).unwrap_or("")
            ),
            _ => {}
        }
    }

    /// Takes in what a key did: scrolls to what it focused, or scrolls the page with an arrow key nothing took.
    fn outcome_of(&mut self, key: NavKey, down: bool, outcome: KeyOutcome) {
        self.outcome(outcome);
        let Some(g) = &self.gfx else { return };
        let h = g.config.height as f32 / g.window.scale_factor() as f32;
        match outcome {
            KeyOutcome::Focused(n) => {
                // The page scrolls as little as shows it.
                if let Some(r) = self.doc.element_rect(n) {
                    if r.y < self.scroll {
                        self.scroll = r.y;
                    } else if r.bottom() > self.scroll + h {
                        self.scroll = (r.bottom() - h).min(r.y);
                    }
                }
            }
            KeyOutcome::Ignored if down => match key {
                NavKey::Up => self.scroll -= LINE,
                NavKey::Down => self.scroll += LINE,
                _ => return,
            },
            _ => {}
        }
        g.window.request_redraw();
        self.clamp_scroll();
        self.hover();
    }

    fn clamp_scroll(&mut self) {
        let Some(g) = &mut self.gfx else { return };
        let scale = g.window.scale_factor() as f32;
        let h = g.config.height as f32 / scale;
        self.scroll = self.scroll.clamp(0.0, (self.page_height - h).max(0.0));
        g.renderer
            .set_view((g.config.width, g.config.height), (0.0, (self.scroll * scale).round()));
    }

    fn draw(&mut self) {
        // Changes made through the document (hover, active) are found by its update, so it runs every frame;
        // with nothing changed it returns at once.
        self.doc.set_time(self.started.elapsed().as_secs_f64());
        self.prepare();
        let Some(g) = &mut self.gfx else { return };
        let texture = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) => t,
            wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                g.surface.configure(&g.device, &g.config);
                t
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                g.surface.configure(&g.device, &g.config);
                g.window.request_redraw();
                return;
            }
            _ => return,
        };
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(g.view_format),
            ..Default::default()
        });
        let mut encoder = g
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        g.renderer.render(&mut encoder, &view);
        g.queue.submit([encoder.finish()]);
        g.window.pre_present_notify();
        g.queue.present(texture);
        // Playing animations draw every frame; the surface's vsync paces them.
        if self.doc.is_animating() {
            g.window.request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. } | StartCause::Init) {
            self.poll_files();
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + POLL));
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        match self.open_window(event_loop) {
            Ok(g) => {
                g.window.request_redraw();
                self.gfx = Some(g);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::KeyboardInput { event, .. } => self.key(&event, event_loop),
            WindowEvent::Resized(size) => {
                if let Some(g) = &mut self.gfx {
                    g.config.width = size.width.max(1);
                    g.config.height = size.height.max(1);
                    g.surface.configure(&g.device, &g.config);
                    g.window.request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let Some(g) = &self.gfx else { return };
                let scale = g.window.scale_factor() as f32;
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * LINE, y * LINE),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32 / scale, p.y as f32 / scale),
                };
                // The innermost scroll container under the pointer that can move takes the wheel, or else the
                // page does.
                let scroller = self
                    .cursor
                    .and_then(|(x, y)| self.doc.scroller_at(x / scale, y / scale + self.scroll, (-dx, -dy)));
                if let Some(n) = scroller {
                    if self.doc.scroll_by(n, (-dx, -dy)) {
                        g.window.request_redraw();
                        self.hover();
                    }
                    return;
                }
                let before = self.scroll;
                self.scroll -= dy;
                self.clamp_scroll();
                if self.scroll != before
                    && let Some(g) = &self.gfx
                {
                    g.window.request_redraw();
                    self.hover();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some((position.x as f32, position.y as f32));
                self.hover();
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = None;
                self.hover();
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                self.pressed = state == Press::Pressed;
                self.doc.set_pressed(User::FIRST, self.hovered.filter(|_| self.pressed));
                // A click: let go over what it went down on.
                if self.pressed {
                    self.press_target = self.hovered;
                } else if let Some(n) = self.press_target.take().filter(|&n| Some(n) == self.hovered) {
                    let outcome = self.doc.activate(User::FIRST, n);
                    self.outcome(outcome);
                }
                if let Some(g) = &self.gfx {
                    if self.pressed
                        && let Some((x, y)) = self.cursor
                    {
                        let scale = g.window.scale_factor() as f32;
                        self.doc.focus_at(User::FIRST, x / scale, y / scale + self.scroll);
                    }
                    g.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.draw(),
            _ => {}
        }
    }
}
