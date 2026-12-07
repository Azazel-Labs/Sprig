//! A window for a Sprig page, drawn on the GPU and reloaded live.
//!
//! [`run`] opens a page in a window. When the page or a style sheet it links to changes on disk, it's read
//! again and the window shows the new version; if the new version has errors, they're printed and the
//! window keeps showing the last version that had none. The window draws only when something changed:
//! a reload, a resize, a scroll (one uniform write, no new upload), or the pointer moving onto another
//! element. `:hover` and `:active` follow the mouse, and a change that only repaints (a hover color) costs a
//! restyle of the elements involved and a rewrite of their GPU instances, not a new frame.
//!
//! With [`Options::threads`] (the default) the work is a pipeline of three threads, as an engine runs it: the
//! window's thread only takes the system's events and passes them on; the page's thread runs the document
//! (input, styles, layout, the display list) and sends each frame's change as a [`FrameDelta`]; the render
//! thread keeps a [`Mirror`] of the display list, uploads what changed and presents. A long restyle or layout
//! never holds up the window's events, and the GPU's work never holds up the next frame's layout.
//!
//! Tab and Shift+Tab move the focus, the arrow keys move it by direction once something's focused (and scroll
//! the page otherwise), and a click focuses what it lands on. Enter, Space let go or a click activates the
//! focused button or link; the window prints which. Typing goes into the focused text field, with the arrow
//! keys, Home, End, Backspace, Delete and Ctrl+A editing it; with [`Options::on_screen_keyboard`], Enter or a
//! click on a field opens Sprig's on-screen keyboard instead. Escape leaves a field, or else closes the window.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use sprig_document::{
    Damage, DisplayList, Document, FrameDelta, Key as NavKey, KeyOutcome, KeyboardMode, Mirror, NodeId, Severity, User,
    Viewport,
};
use sprig_wgpu::{Renderer, block_on, wgpu};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState as Press, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey, SmolStr};
use winit::window::{Window, WindowId};

/// How often the page's files are checked for changes.
const POLL: Duration = Duration::from_millis(100);
/// CSS pixels per mouse-wheel line.
const LINE: f32 = 40.0;
/// Frame deltas in flight between the page's thread and the render thread: the page's thread records the next
/// frame while the render thread draws this one, and waits when it's that far ahead.
const DELTAS: usize = 2;

/// How to open the window.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// The window's initial inner size, in CSS pixels.
    pub size: (f32, f32),
    /// Look for font families among the installed fonts (see [`Document::set_system_fonts`]).
    pub system_fonts: bool,
    /// Type into text fields on Sprig's on-screen keyboard (see [`KeyboardMode::OnScreen`]).
    pub on_screen_keyboard: bool,
    /// Run the page on a thread of its own and draw on another, leaving the window's thread only its events
    /// (the default); without it all three run on the window's thread, one after another.
    pub threads: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            size: (1000.0, 750.0),
            system_fonts: false,
            on_screen_keyboard: false,
            threads: true,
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
    let page = Page::new(page.to_path_buf(), options, doc);
    if options.threads {
        let event_loop = EventLoop::<Closed>::with_user_event()
            .build()
            .map_err(|e| e.to_string())?;
        let mut app = Piped {
            proxy: event_loop.create_proxy(),
            page: Some(page),
            window: None,
            inbox: None,
            threads: Vec::new(),
            error: None,
        };
        event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
        app.stop();
        app.error.map_or(Ok(()), Err)
    } else {
        let mut app = App {
            page,
            gfx: None,
            list: None,
            error: None,
        };
        let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
        event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
        app.error.map_or(Ok(()), Err)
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

/// What the window tells the page, taken out of the system's events so it can go to another thread.
#[derive(Clone, Debug)]
enum Input {
    /// The window's inner size in device pixels, and device pixels per CSS pixel.
    Resized {
        size: (u32, u32),
        scale: f32,
    },
    Modifiers(ModifiersState),
    Key {
        key: Key,
        text: Option<SmolStr>,
        down: bool,
    },
    Wheel(MouseScrollDelta),
    /// The pointer, in window pixels, or `None` when it left the window.
    Cursor(Option<(f32, f32)>),
    /// The left button going down or up.
    Button(bool),
    /// The system wants the window drawn again.
    Redraw,
}

impl Input {
    /// What `event` tells the page, if anything.
    fn of(event: &WindowEvent, window: &Window) -> Option<Input> {
        let resized = |size: winit::dpi::PhysicalSize<u32>, scale: f64| Input::Resized {
            size: (size.width.max(1), size.height.max(1)),
            scale: scale as f32,
        };
        Some(match event {
            WindowEvent::Resized(size) => resized(*size, window.scale_factor()),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => resized(window.inner_size(), *scale_factor),
            WindowEvent::ModifiersChanged(m) => Input::Modifiers(m.state()),
            WindowEvent::KeyboardInput { event, .. } => Input::Key {
                key: event.logical_key.clone(),
                text: event.text.clone(),
                down: event.state == Press::Pressed,
            },
            WindowEvent::MouseWheel { delta, .. } => Input::Wheel(*delta),
            WindowEvent::CursorMoved { position, .. } => Input::Cursor(Some((position.x as f32, position.y as f32))),
            WindowEvent::CursorLeft { .. } => Input::Cursor(None),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => Input::Button(*state == Press::Pressed),
            WindowEvent::RedrawRequested => Input::Redraw,
            _ => return None,
        })
    }
}

/// The page and what the window's input did to it: everything but the window and the GPU, so it can run on a
/// thread of its own.
struct Page {
    path: PathBuf,
    options: Options,
    doc: Document,
    watched: Vec<(PathBuf, Option<SystemTime>)>,
    /// The window's inner size, in device pixels.
    size: (u32, u32),
    /// Device pixels per CSS pixel.
    scale: f32,
    /// How far the page is scrolled, in CSS pixels.
    scroll: f32,
    /// The laid-out page's height, in CSS pixels.
    page_height: f32,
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
    /// Something changed that needs a frame.
    redraw: bool,
    /// The page asked for the window to close.
    exit: bool,
    /// The page was read again since the last frame: its text engine numbers its fonts afresh.
    reloaded: bool,
    /// The system asked for the window to be drawn again, changed or not.
    exposed: bool,
}

impl Page {
    fn new(path: PathBuf, options: Options, doc: Document) -> Page {
        Page {
            watched: watch_list(&path, &doc),
            path,
            options,
            doc,
            size: (1, 1),
            scale: 1.0,
            scroll: 0.0,
            page_height: 0.0,
            printed: 0,
            cursor: None,
            hovered: None,
            pressed: false,
            press_target: None,
            modifiers: ModifiersState::empty(),
            started: Instant::now(),
            redraw: true,
            exit: false,
            reloaded: false,
            exposed: false,
        }
    }

    /// The window's height in CSS pixels.
    fn height(&self) -> f32 {
        self.size.1 as f32 / self.scale
    }

    /// Reads the page again if any of its files changed.
    fn poll_files(&mut self) {
        let changed = self.watched.iter().any(|(p, t)| modified(p) != *t);
        if !changed {
            return;
        }
        match Document::open(&self.path) {
            Ok(mut doc) => {
                configure(&mut doc, &self.options);
                let errors = report(&doc, &self.path, "reloaded");
                // Watch what the new version links to, so fixing an error is noticed too.
                self.watched = watch_list(&self.path, &doc);
                if errors == 0 {
                    self.doc = doc;
                    self.printed = 0;
                    self.hovered = None;
                    self.pressed = false;
                    self.started = Instant::now();
                    self.reloaded = true;
                    self.redraw = true;
                } else {
                    eprintln!("still showing the last version without errors");
                }
            }
            Err(e) => {
                // Editors often replace a file by deleting and renaming; the next poll sees the new one.
                eprintln!("can't read {}: {e}", self.path.display());
                for (p, t) in &mut self.watched {
                    *t = modified(p);
                }
            }
        }
    }

    /// Brings the frame up to date for the window's size and the clock, and says what changed.
    fn update(&mut self) -> Damage {
        // Changes made through the document (hover, active) are found by its update, so it runs every frame;
        // with nothing changed it returns at once.
        self.doc.set_time(self.started.elapsed().as_secs_f64());
        let damage = self.doc.update(Viewport {
            width: self.size.0 as f32 / self.scale,
            height: self.height(),
            auto_height: true,
        });
        let frame = self.doc.current().expect("a frame after an update");
        for d in &frame.diagnostics[self.printed..] {
            eprint!("{}", self.doc.render_diagnostics(std::slice::from_ref(d)));
        }
        self.printed = frame.diagnostics.len();
        self.page_height = frame.layout.size.1;
        self.clamp_scroll();
        damage
    }

    /// The renderer's view: the target's size, and the page pixel at its top-left corner.
    fn view(&self) -> View {
        (self.size, (0.0, (self.scroll * self.scale).round()))
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Resized { size, scale } => {
                self.size = size;
                self.scale = scale;
                self.redraw = true;
            }
            Input::Modifiers(m) => self.modifiers = m,
            Input::Key { key, text, down } => self.key(&key, text.as_deref(), down),
            Input::Wheel(delta) => self.wheel(delta),
            Input::Cursor(at) => {
                self.cursor = at;
                self.hover();
            }
            Input::Button(down) => self.button(down),
            Input::Redraw => {
                self.redraw = true;
                self.exposed = true;
            }
        }
    }

    /// Moves `:hover` to the element under the pointer, if that changed.
    fn hover(&mut self) {
        let scale = self.scale;
        let target = self
            .cursor
            .and_then(|(x, y)| self.doc.hit_test(x / scale, y / scale + self.scroll));
        if target == self.hovered {
            return;
        }
        self.redraw = true;
        self.doc.set_hovered(User::FIRST, target);
        if self.pressed {
            self.doc.set_pressed(User::FIRST, target);
        }
        self.hovered = target;
    }

    /// A key going down or up: one that moves the focus or acts on it, or edits the focused text field; or else
    /// what it types, into the field.
    fn key(&mut self, logical: &Key, text: Option<&str>, down: bool) {
        let ctrl = self.modifiers.control_key();
        let key = match logical {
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
                    self.exit = true;
                    return;
                }
                self.doc.focus(User::FIRST, None, sprig_document::FocusFrom::Keyboard);
            } else if let Some(text) = text.filter(|_| !ctrl)
                && self.doc.insert_text(User::FIRST, text)
                && let Some(n) = self.doc.editing(User::FIRST)
            {
                self.outcome(KeyOutcome::Edited(n));
            }
            self.redraw = true;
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
        let h = self.height();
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
        self.redraw = true;
        self.clamp_scroll();
        self.hover();
    }

    fn wheel(&mut self, delta: MouseScrollDelta) {
        let scale = self.scale;
        let (dx, dy) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (x * LINE, y * LINE),
            MouseScrollDelta::PixelDelta(p) => (p.x as f32 / scale, p.y as f32 / scale),
        };
        // The innermost scroll container under the pointer that can move takes the wheel, or else the page does.
        let scroller = self
            .cursor
            .and_then(|(x, y)| self.doc.scroller_at(x / scale, y / scale + self.scroll, (-dx, -dy)));
        if let Some(n) = scroller {
            if self.doc.scroll_by(n, (-dx, -dy)) {
                self.redraw = true;
                self.hover();
            }
            return;
        }
        let before = self.scroll;
        self.scroll -= dy;
        self.clamp_scroll();
        if self.scroll != before {
            self.redraw = true;
            self.hover();
        }
    }

    fn button(&mut self, down: bool) {
        self.pressed = down;
        self.doc.set_pressed(User::FIRST, self.hovered.filter(|_| down));
        // A click: let go over what it went down on.
        if down {
            self.press_target = self.hovered;
            if let Some((x, y)) = self.cursor {
                self.doc
                    .focus_at(User::FIRST, x / self.scale, y / self.scale + self.scroll);
            }
        } else if let Some(n) = self.press_target.take().filter(|&n| Some(n) == self.hovered) {
            let outcome = self.doc.activate(User::FIRST, n);
            self.outcome(outcome);
        }
        self.redraw = true;
    }

    fn clamp_scroll(&mut self) {
        self.scroll = self.scroll.clamp(0.0, (self.page_height - self.height()).max(0.0));
    }
}

/// The root target's size in device pixels, and the page pixel at its top-left corner.
type View = ((u32, u32), (f32, f32));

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

impl Gfx {
    fn open(event_loop: &ActiveEventLoop, page: &Path, options: &Options) -> Result<Gfx, String> {
        let name = page
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let attrs = Window::default_attributes()
            .with_title(format!("{name} - Sprig"))
            .with_inner_size(LogicalSize::new(options.size.0, options.size.1));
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

    /// What the window tells the page when it opens: its size.
    fn opened(&self) -> Input {
        let size = self.window.inner_size();
        Input::Resized {
            size: (size.width.max(1), size.height.max(1)),
            scale: self.window.scale_factor() as f32,
        }
    }

    /// Draws what's prepared at `view` and presents it. Returns false when the surface had to be configured
    /// again and nothing was drawn: the caller tries again.
    fn present(&mut self, view: View) -> bool {
        if view.0 != (self.config.width, self.config.height) {
            (self.config.width, self.config.height) = view.0;
            self.surface.configure(&self.device, &self.config);
        }
        self.renderer.set_view(view.0, view.1);
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) => t,
            wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                self.surface.configure(&self.device, &self.config);
                t
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return false;
            }
            _ => return true,
        };
        let target = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.view_format),
            ..Default::default()
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.renderer.render(&mut encoder, &target);
        self.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        self.queue.present(texture);
        true
    }
}

/// The window with everything on its thread.
struct App {
    page: Page,
    gfx: Option<Gfx>,
    /// The display list on the GPU, in device pixels, and the scale it was made at.
    list: Option<(DisplayList, f32)>,
    error: Option<String>,
}

impl App {
    /// Brings the frame up to date and uploads what changed: nothing when nothing did, the changed instances
    /// after a paint-only change, the whole list otherwise.
    fn prepare(&mut self) {
        let Some(g) = &mut self.gfx else { return };
        let page = &mut self.page;
        if std::mem::take(&mut page.reloaded) {
            self.list = None;
            g.renderer.forget_glyphs();
        }
        let damage = page.update();
        let scale = page.scale;
        let frame = page.doc.current().expect("a frame after an update");
        match (damage, &mut self.list) {
            // Running transitions move with the clock alone.
            (Damage::None, Some((_, s))) if *s == scale => g.renderer.set_time(frame.display_list.time),
            (Damage::Paint(ranges), Some((list, s))) if *s == scale => {
                list.patch_scaled(&frame.display_list, &ranges, scale);
                g.renderer
                    .patch(&g.device, &g.queue, list, &ranges, page.doc.engine_mut());
                page.doc.give_back(ranges);
            }
            (damage, _) => {
                let list = frame.display_list.scaled(scale);
                g.renderer.prepare(&g.device, &g.queue, &list, page.doc.engine_mut());
                self.list = Some((list, scale));
                if let Damage::Paint(ranges) = damage {
                    page.doc.give_back(ranges);
                }
            }
        }
    }

    fn draw(&mut self) {
        self.prepare();
        let Some(g) = &mut self.gfx else { return };
        if !g.present(self.page.view()) {
            g.window.request_redraw();
        }
        // Playing animations draw every frame; the surface's vsync paces them.
        if self.page.doc.is_animating() {
            g.window.request_redraw();
        }
    }

    /// Acts on what the page asked for.
    fn settle(&mut self, event_loop: &ActiveEventLoop) {
        if self.page.exit {
            event_loop.exit();
        }
        if std::mem::take(&mut self.page.redraw)
            && let Some(g) = &self.gfx
        {
            g.window.request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. } | StartCause::Init) {
            self.page.poll_files();
            self.settle(event_loop);
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + POLL));
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        match Gfx::open(event_loop, &self.page.path, &self.page.options) {
            Ok(g) => {
                self.page.input(g.opened());
                self.gfx = Some(g);
                self.settle(event_loop);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(g) = &self.gfx else { return };
        match Input::of(&event, &g.window) {
            Some(Input::Redraw) => self.draw(),
            Some(input) => self.page.input(input),
            None if matches!(event, WindowEvent::CloseRequested) => event_loop.exit(),
            None => {}
        }
        self.settle(event_loop);
    }
}

/// The page's thread was done: it closed the window, or a thread of the pipeline stopped.
#[derive(Clone, Copy, Debug)]
struct Closed;

/// What the page's thread hears: the window's input, a frame delta the render thread is done with, or that the
/// window closed.
enum ToPage {
    Input(Input),
    Spare(FrameDelta),
    Close,
}

/// A frame for the render thread: the change to its mirror, where to draw it, and whether the page was read
/// again (its glyphs are another text engine's).
struct Frame {
    delta: FrameDelta,
    view: View,
    fresh: bool,
}

/// Tells the window's thread when a pipeline thread ends, however it ends (a panic too), so it doesn't wait on
/// a pipeline that stopped.
struct CloseOnDrop(EventLoopProxy<Closed>);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        // After the window closed nothing listens; that's fine.
        _ = self.0.send_event(Closed);
    }
}

/// The window with the page and the GPU on threads of their own.
struct Piped {
    proxy: EventLoopProxy<Closed>,
    /// The page, until the window opens and it goes to its thread.
    page: Option<Page>,
    window: Option<Arc<Window>>,
    inbox: Option<Sender<ToPage>>,
    threads: Vec<JoinHandle<()>>,
    error: Option<String>,
}

impl Piped {
    /// Starts the pipeline for a window that just opened.
    fn start(&mut self, mut page: Page, gfx: Gfx) -> Result<(), String> {
        let (inbox, page_inbox) = mpsc::channel();
        let (frames, render_frames) = mpsc::channel();
        page.input(gfx.opened());
        self.window = Some(gfx.window.clone());
        let back = inbox.clone();
        let close = CloseOnDrop(self.proxy.clone());
        let render = std::thread::Builder::new()
            .name("sprig render".into())
            .spawn(move || {
                let _close = close;
                render_thread(gfx, &render_frames, &back);
            })
            .map_err(|e| e.to_string())?;
        self.threads.push(render);
        let close = CloseOnDrop(self.proxy.clone());
        let page = std::thread::Builder::new()
            .name("sprig page".into())
            .spawn(move || {
                let _close = close;
                page_thread(page, &page_inbox, &frames);
            })
            .map_err(|e| e.to_string())?;
        self.threads.push(page);
        self.inbox = Some(inbox);
        Ok(())
    }

    /// Stops the pipeline and waits for its threads.
    fn stop(&mut self) {
        if let Some(inbox) = self.inbox.take() {
            _ = inbox.send(ToPage::Close);
        }
        for t in self.threads.drain(..) {
            let name = t.thread().name().unwrap_or("a pipeline").to_owned();
            if t.join().is_err() && self.error.is_none() {
                self.error = Some(format!("the {name} thread stopped with a panic"));
            }
        }
    }
}

impl ApplicationHandler<Closed> for Piped {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let Some(page) = self.page.take() else { return };
        let started = Gfx::open(event_loop, &page.path, &page.options).and_then(|gfx| self.start(page, gfx));
        if let Err(e) = started {
            self.error = Some(e);
            event_loop.exit();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, _: Closed) {
        event_loop.exit();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let (Some(window), Some(inbox)) = (&self.window, &self.inbox) else {
            return;
        };
        if matches!(event, WindowEvent::CloseRequested) {
            event_loop.exit();
        } else if let Some(input) = Input::of(&event, window)
            && inbox.send(ToPage::Input(input)).is_err()
        {
            event_loop.exit();
        }
    }
}

/// The page's thread: takes in the window's input, watches the page's files, and records a frame delta for the
/// render thread whenever something changed or an animation plays, as fast as the render thread hands deltas
/// back (the display's refresh, through its vsync).
fn page_thread(mut page: Page, inbox: &Receiver<ToPage>, frames: &Sender<Frame>) {
    let mut spares: Vec<FrameDelta> = (0..DELTAS).map(|_| FrameDelta::new()).collect();
    let mut next_poll = Instant::now();
    // What the render thread last got: its view and scale, and whether an animation was playing.
    let mut sent: Option<(View, f32)> = None;
    let mut animated = false;
    loop {
        let due = page.redraw || page.doc.is_animating() || animated;
        let first = if due && !spares.is_empty() {
            inbox.try_recv().map_err(|e| match e {
                TryRecvError::Empty => RecvTimeoutError::Timeout,
                TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
            })
        } else {
            inbox.recv_timeout(next_poll.saturating_duration_since(Instant::now()))
        };
        let mut message = match first {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Everything waiting goes in before the frame.
        while let Some(m) = message {
            match m {
                ToPage::Input(input) => page.input(input),
                ToPage::Spare(delta) => spares.push(delta),
                ToPage::Close => return,
            }
            message = inbox.try_recv().ok();
        }
        if page.exit {
            return;
        }
        if Instant::now() >= next_poll {
            page.poll_files();
            next_poll = Instant::now() + POLL;
        }
        let due = page.redraw || page.doc.is_animating() || animated;
        if !due {
            continue;
        }
        let Some(mut delta) = spares.pop() else { continue };
        page.redraw = false;
        let mut damage = page.update();
        let view = page.view();
        let fresh = std::mem::take(&mut page.reloaded);
        let exposed = std::mem::take(&mut page.exposed);
        let scaled = sent.is_some_and(|(_, s)| s == page.scale);
        if !scaled && let Damage::Paint(ranges) = std::mem::replace(&mut damage, Damage::Full) {
            page.doc.give_back(ranges);
        }
        let animating = page.doc.is_animating();
        let unchanged = matches!(damage, Damage::None) && !fresh && sent.is_some_and(|(v, _)| v == view);
        if unchanged && !exposed && !animating && !animated {
            spares.push(delta);
            continue;
        }
        page.doc.record_delta(&damage, page.scale, &mut delta);
        if let Damage::Paint(ranges) = damage {
            page.doc.give_back(ranges);
        }
        if frames.send(Frame { delta, view, fresh }).is_err() {
            return;
        }
        sent = Some((view, page.scale));
        animated = animating;
    }
}

/// The render thread: applies each frame delta to its mirror of the display list, uploads what changed, and
/// presents. When deltas queued up behind a slow present, it takes them all in and draws once. It hands deltas
/// back only after presenting, so the page's thread records frames as fast as the display shows them and no
/// faster.
fn render_thread(mut gfx: Gfx, frames: &Receiver<Frame>, back: &Sender<ToPage>) {
    let mut mirror = Mirror::new();
    let mut done = Vec::with_capacity(DELTAS);
    while let Ok(mut frame) = frames.recv() {
        let view = loop {
            if frame.fresh {
                mirror = Mirror::new();
                gfx.renderer.forget_glyphs();
            }
            mirror.apply(&frame.delta);
            let (list, glyphs) = (&mirror.list, &mut mirror.glyphs);
            let delta = &frame.delta;
            if delta.is_full()
                || !gfx
                    .renderer
                    .patch(&gfx.device, &gfx.queue, list, delta.ranges(), glyphs)
            {
                gfx.renderer.prepare(&gfx.device, &gfx.queue, list, glyphs);
            }
            gfx.renderer.set_time(delta.time());
            let view = frame.view;
            done.push(frame.delta);
            match frames.try_recv() {
                Ok(next) => frame = next,
                Err(_) => break view,
            }
        };
        // A surface out of date is configured again and drawn once more.
        if !gfx.present(view) {
            gfx.present(view);
        }
        for delta in done.drain(..) {
            if back.send(ToPage::Spare(delta)).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
