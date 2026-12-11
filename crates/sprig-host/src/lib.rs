//! A window for a Sprig page, drawn on the GPU and reloaded live.
//!
//! [`run`] opens a page in a window. When the page or a style sheet it links to changes on disk, it's read
//! again and the window shows the new version; if the new version has errors, they're printed and the
//! window keeps showing the last version that had none. The window draws every frame, as a game does, and
//! each frame costs what changed: nothing uploads when nothing did, a scroll is one uniform write, and
//! `:hover` and `:active` follow the mouse, a change that only repaints (a hover color) costing a restyle of
//! the elements involved and a rewrite of their GPU instances, not a new frame.
//!
//! With [`Options::threads`] (the default) the work is a pipeline of three threads, as an engine runs it: the
//! window's thread only takes the system's events and passes them on; the page's thread runs the document
//! (input, styles, layout, the display list) and sends each frame's change as a [`FrameDelta`](sprig_document::FrameDelta); the render
//! thread keeps a [`Mirror`](sprig_document::Mirror) of the display list, uploads what changed and presents. A long restyle or layout
//! never holds up the window's events, and the GPU's work never holds up the next frame's layout.
//!
//! The window's input goes to the page through [`Document::input`] as it comes: the mouse (every button), touch
//! (taps, drags that scroll and fling, pinches), a touchpad's gestures, keys named as a browser names them on
//! whatever layout is on, and the system's input method, which is turned on while a field's being typed into
//! (off for a password) with its candidates by the caret. Tab and Shift+Tab move the focus, the arrow keys move
//! it by direction once something's focused, and a click focuses what it lands on. Enter, Space let go or a
//! click activates the focused button or link; the window prints which. What the page doesn't take scrolls the
//! page: the wheel past a scroll container's end, the arrow and page keys, a fling. Copy, cut and paste use the
//! system's clipboard, so text moves between the page and other programs, or the one in [`Options::clipboard`]. With [`Options::on_screen_keyboard`], Enter or a click on a field opens
//! Sprig's on-screen keyboard instead. Escape leaves a field, or else closes the window.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

pub use clipboard::SharedClipboard;
/// What a clipboard given in [`Options::clipboard`] implements.
pub use sprig_document::Clipboard;
use sprig_document::{
    Button, Damage, Document, DragData, DragItem, FieldKind, Gesture, Input as PageInput, KeyEvent, KeyOutcome,
    KeyboardMode, ListChange, Modifiers, Pointer, PointerKind, Response, ScaledList, ScreenDensity, Severity, User,
    Viewport,
};
use sprig_fx::effect::Effects;
use sprig_wgpu::{ATLAS_BUDGET, IMAGE_ATLAS_BUDGET};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{MouseScrollDelta, StartCause, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::ModifiersState;
use winit::window::{CursorIcon, ImePurpose, Window, WindowId};

use clipboard::WindowClipboard;
use gfx::{Gfx, View};
use input::{FileDrag, Input};
use pipeline::{Closed, Piped};

/// How often the page's files are checked for changes.
const POLL: Duration = Duration::from_millis(100);
/// CSS pixels per mouse-wheel line, and per arrow key.
const LINE: f32 = sprig_document::WHEEL_LINE;
/// How much of the window's height Page Up and Page Down scroll by: what's left shows what came before.
const PAGE: f32 = 0.875;
/// Frame deltas in flight between the page's thread and the render thread: the page's thread records the next
/// frame while the render thread draws this one, and waits when it's that far ahead.
const DELTAS: usize = 2;

/// How to open the window.
#[derive(Clone, Debug)]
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
    /// The clipboard copy and paste go through. `None` (the default) is the system's, with the
    /// `system-clipboard` feature (on by default), or one the window keeps for itself where there's no system
    /// clipboard or without the feature.
    pub clipboard: Option<SharedClipboard>,
    /// The effects pages can name in CSS (`effect: <name>`), given to the page each time it's read (see
    /// [`Document::set_effects`]). None by default.
    pub effects: Effects,
    /// The bytes the renderer's atlas of glyph and path masks may take, [`ATLAS_BUDGET`] (16 MiB) by default: past
    /// it, the least recently used pages of masks are let go of (see [`Renderer::set_atlas_budget`](sprig_wgpu::Renderer::set_atlas_budget)).
    pub atlas_budget: u64,
    /// The bytes the renderer's atlas of images may take, [`IMAGE_ATLAS_BUDGET`] (64 MiB) by default (see
    /// [`Renderer::set_image_atlas_budget`](sprig_wgpu::Renderer::set_image_atlas_budget)).
    pub image_atlas_budget: u64,
    /// Wait for the display's refresh to present each frame (the default); without it frames are drawn as fast as
    /// the page and the GPU go, to see how fast that is.
    pub vsync: bool,
    /// Show frames a second and frame times in the window's title, twice a second.
    pub show_fps: bool,
    /// How big a CSS pixel is on the screen, in place of what the window finds (see
    /// [`Document::set_screen_density`]): `None` (the default) measures the screen the window is on where the
    /// system says how big it is (a monitor's EDID on Windows and Linux, the display's size on macOS), and
    /// guesses CSS's inch where it doesn't.
    pub screen_density: Option<ScreenDensity>,
}

/// What builds an app's UI each frame, from Rust: called with the page and its clock in seconds before each
/// update, it handles what input did since the last frame (the document's events) and builds or changes the UI.
pub type FrameFn = Box<dyn FnMut(&mut Document, f64)>;

/// Makes the app on the page's thread, given the page to mount on: see [`run_app`]. It's sent to that thread, so
/// it's `Send`; the app it makes stays there and needn't be.
pub type MakeApp = Box<dyn FnOnce(&mut Document) -> FrameFn + Send>;

impl Default for Options {
    fn default() -> Options {
        Options {
            size: (1000.0, 750.0),
            system_fonts: false,
            on_screen_keyboard: false,
            threads: true,
            clipboard: None,
            effects: Effects::new(),
            atlas_budget: ATLAS_BUDGET,
            image_atlas_budget: IMAGE_ATLAS_BUDGET,
            vsync: true,
            show_fps: false,
            screen_density: None,
        }
    }
}

/// Sets a newly read document up as the options say.
fn configure(doc: &mut Document, options: &Options) {
    doc.set_system_fonts(options.system_fonts);
    doc.set_effects(options.effects.clone());
    if options.on_screen_keyboard {
        doc.set_keyboard_mode(User::FIRST, KeyboardMode::OnScreen);
    }
}

/// Opens `page` in a window and runs until it's closed.
pub fn run(page: &Path, options: Options) -> Result<(), String> {
    let mut doc = Document::open(page).map_err(|e| format!("can't read {}: {e}", page.display()))?;
    configure(&mut doc, &options);
    report(&doc, page, "opened");
    run_page(Page::new(page.to_path_buf(), options, doc))
}

/// Opens a window titled `name` on `doc` (an empty `Document::new()`, or one an app's markup made) and runs the
/// app `make` mounts on it until the window's closed, as an app would run: the page and the app on a thread of
/// their own, drawn on another (unless [`Options::threads`] is off). Each frame the app builds before the page's
/// update; nothing is reloaded from files.
pub fn run_app(name: &str, doc: Document, options: Options, make: MakeApp) -> Result<(), String> {
    let mut doc = doc;
    configure(&mut doc, &options);
    let mut page = Page::new(PathBuf::from(name), options, doc);
    page.watched.clear();
    page.make = Some(make);
    run_page(page)
}

fn run_page(page: Page) -> Result<(), String> {
    let threads = page.options.threads;
    if threads {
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
            app: None,
            gfx: None,
            list: ScaledList::new(),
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
    /// Where the pointer was last seen over the window, in window pixels: where a drag of files is taken to be,
    /// as the system doesn't say.
    last_cursor: (f32, f32),
    /// Files the system drags over the window, or dropped on it, not yet told to the page.
    files: FileDrag,
    /// The modifier keys held (Shift+Tab moves the focus back).
    modifiers: ModifiersState,
    /// The window, once it's open, for what the page wants of it (its input method, its cursor).
    window: Option<Arc<Window>>,
    /// What the window was last asked of its input method: on (off for a password) and where the caret is,
    /// while a field's being typed into.
    asked_ime: Option<(bool, (i32, i32, u32, u32))>,
    /// The cursor the window shows.
    shown_cursor: String,
    /// An input method is composing: the keys it takes type nothing of their own.
    composing: bool,
    /// While fingers are down, how far the page was scrolled when the first came down.
    touch_scroll: Option<f32>,
    /// What was last copied or cut, for pasting: plugged into the page, which copies and pastes through it.
    clipboard: SharedClipboard,
    /// When the page's animations started: when it was opened or last reloaded.
    started: Instant,
    /// Something changed that needs a frame.
    redraw: bool,
    /// The page asked for the window to close.
    exit: bool,
    /// The page was read again since the last frame: its text engine numbers its fonts afresh.
    reloaded: bool,
    /// Makes the app that builds the page from Rust, until it's made on the page's thread.
    make: Option<MakeApp>,
}

impl Page {
    fn new(path: PathBuf, options: Options, mut doc: Document) -> Page {
        let clipboard = options
            .clipboard
            .clone()
            .unwrap_or_else(|| SharedClipboard::new(WindowClipboard::default()));
        doc.set_clipboard(Some(Box::new(clipboard.clone())));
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
            last_cursor: (0.0, 0.0),
            files: FileDrag::default(),
            modifiers: ModifiersState::empty(),
            window: None,
            asked_ime: None,
            shown_cursor: "default".to_owned(),
            composing: false,
            touch_scroll: None,
            clipboard,
            started: Instant::now(),
            redraw: true,
            exit: false,
            reloaded: false,
            make: None,
        }
    }

    /// The window's height in CSS pixels.
    fn height(&self) -> f32 {
        self.size.1 as f32 / self.scale
    }

    /// Reads the page again if any of its files changed.
    fn poll_files(&mut self) {
        if self.watched.is_empty() {
            return;
        }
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
                    // Scrolled places, focus, and what's been typed, checked and picked carry over.
                    doc.keep_state_from(&self.doc);
                    doc.set_clipboard(Some(Box::new(self.clipboard.clone())));
                    doc.set_screen_density(self.doc.screen_density());
                    self.doc = doc;
                    self.printed = 0;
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

    /// Tells the page of the files the system drags over the window, or dropped on it, as they're known: the
    /// system tells them one by one, so they're told together, before the next frame. A drop waits for the
    /// first move of the pointer after it (where it is), or a tenth of a second, unless it's `now`.
    fn tell_file_drag(&mut self, now: bool) {
        let files =
            |paths: &[PathBuf]| DragData::new(paths.iter().map(|p| DragItem::file(p.to_string_lossy())).collect());
        let (x, y) = self.on_page(self.cursor.unwrap_or(self.last_cursor));
        if !self.files.told && !self.files.hovered.is_empty() {
            let data = files(&self.files.hovered);
            let r = self.doc.input(User::FIRST, PageInput::DragEnter { data: &data, x, y });
            self.files.told = true;
            self.respond(r);
        }
        let waited = self
            .files
            .dropped_at
            .is_some_and(|t| t.elapsed() >= Duration::from_millis(100));
        if !self.files.dropped.is_empty() && (now || waited) {
            let data = files(&self.files.dropped);
            let r = self.doc.input(
                User::FIRST,
                PageInput::Drop {
                    data: Some(&data),
                    x,
                    y,
                },
            );
            if let KeyOutcome::Dropped(n) = r.outcome {
                println!("dropped {} file(s) on {}", data.items.len(), self.doc.selector(n));
            }
            self.respond(r);
            self.files = FileDrag::default();
        }
    }

    /// Brings the frame up to date for the window's size and the clock, and says what changed.
    fn update(&mut self, app: &mut Option<FrameFn>) -> Damage {
        self.tell_file_drag(false);
        // Changes made through the document (hover, active) are found by its update, so it runs every frame;
        // with nothing changed it returns at once.
        let now = self.now();
        self.doc.set_time(now);
        if let Some(make) = self.make.take() {
            *app = Some(make(&mut self.doc));
        }
        if let Some(app) = app {
            app(&mut self.doc, now);
        }
        // A fling or a gamepad's stick scrolling the page, past what's on it.
        let (_, dy) = self.doc.take_unscrolled();
        if dy != 0.0 {
            self.scroll += dy;
            self.redraw = true;
        }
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
        self.sync_window();
        damage
    }

    /// The renderer's view: the target's size, and the page pixel at its top-left corner.
    fn view(&self) -> View {
        (self.size, (0.0, (self.scroll * self.scale).round()))
    }

    /// Tells the page the screen's density, unless the options say another, printing it when it changes.
    fn set_density(&mut self, found: ScreenDensity) {
        let density = self.options.screen_density.unwrap_or(found);
        if density != self.doc.screen_density() {
            eprintln!(
                "screen: {:.0} CSS pixels an inch ({})",
                density.css_px_per_inch,
                density.source.name()
            );
            self.doc.set_screen_density(density);
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Resized { size, scale, density } => {
                self.size = size;
                self.scale = scale;
                self.redraw = true;
                self.set_density(density);
            }
            Input::Density(density) => self.set_density(density),
            Input::Modifiers(m) => self.modifiers = m,
            Input::Key {
                key,
                code,
                text,
                down,
                repeat,
            } => self.key(&key, &code, text.as_deref(), down, repeat),
            Input::Wheel(delta) => self.wheel(delta),
            Input::Cursor(at) => {
                self.cursor = at;
                if let Some(at) = at {
                    self.last_cursor = at;
                    // The first move after a drop says where it was.
                    self.tell_file_drag(true);
                    if self.files.told {
                        let (x, y) = self.on_page(at);
                        let r = self.doc.input(User::FIRST, PageInput::DragOver { x, y });
                        self.respond(r);
                    }
                }
                self.hover();
            }
            Input::HoveredFile(path) => {
                if self.files.told || !self.files.dropped.is_empty() {
                    // A new drag.
                    self.tell_file_drag(true);
                    self.files.hovered.clear();
                    self.files.told = false;
                }
                self.files.hovered.push(path);
            }
            Input::DroppedFile(path) => {
                if self.files.dropped.is_empty() {
                    self.files.dropped_at = Some(Instant::now());
                }
                self.files.dropped.push(path);
            }
            Input::FileDragLeft => {
                self.files.hovered.clear();
                if std::mem::take(&mut self.files.told) {
                    let r = self.doc.input(User::FIRST, PageInput::DragLeave);
                    self.respond(r);
                }
            }
            Input::Button { button, down } => {
                let Some(pointer) = self.mouse() else { return };
                let r = if down {
                    self.doc.input(User::FIRST, PageInput::PointerDown { pointer, button })
                } else {
                    self.doc.input(User::FIRST, PageInput::PointerUp { pointer, button })
                };
                self.respond(r);
            }
            Input::Touch { id, phase, at, force } => self.touch(id, phase, at, force),
            Input::Gesture { pan, scale, rotation } => {
                let Some(p) = self.mouse() else { return };
                let s = self.scale;
                let g = Gesture::at(p.x, p.y)
                    .with_pan(pan.0 / s, pan.1 / s)
                    .with_scale(scale)
                    .with_rotation(rotation);
                let r = self.doc.input(User::FIRST, PageInput::Gesture(g));
                self.respond(r);
            }
            Input::Preedit(text, cursor) => {
                let r = self.doc.input(User::FIRST, PageInput::Compose { text: &text, cursor });
                self.composing = !text.is_empty() && r.taken;
                self.respond(r);
            }
            Input::Commit(text) => {
                self.composing = false;
                let r = self.doc.input(User::FIRST, PageInput::Text(&text));
                self.respond(r);
            }
            Input::Blur => {
                self.composing = false;
                let r = self.doc.input(User::FIRST, PageInput::Blur);
                self.respond(r);
            }
            Input::Redraw => self.redraw = true,
        }
        self.sync_window();
    }

    /// Seconds since the page's clock started: when each event happened, for double clicks and flings.
    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// A point on the window, in window pixels, on the page in CSS pixels, scrolled.
    fn on_page(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (x / self.scale, y / self.scale + self.scroll)
    }

    /// The mouse on the page, now, if it's over the window.
    fn mouse(&self) -> Option<Pointer> {
        let (x, y) = self.on_page(self.cursor?);
        Some(Pointer::mouse(x, y).at_time(self.now()))
    }

    /// Tells the page where the mouse is on it; it moves `:hover` (and `:active`, with a button down, or a text
    /// selection being dragged) to what's under it.
    fn hover(&mut self) {
        let r = match self.mouse() {
            Some(p) => self.doc.input(User::FIRST, PageInput::PointerMove(p)),
            None => self
                .doc
                .input(User::FIRST, PageInput::PointerLeave(Pointer::mouse(0.0, 0.0))),
        };
        self.respond(r);
    }

    /// A finger: it presses and taps, drags to scroll (the page too, with what no scroll container under it
    /// takes) and flings, and two of them pinch.
    fn touch(&mut self, id: u64, phase: TouchPhase, at: (f32, f32), force: Option<f32>) {
        // While fingers are down they're on the page as it was scrolled when the first came down: the page
        // scrolling under a finger mustn't read as the finger moving.
        let scroll = *self.touch_scroll.get_or_insert(self.scroll);
        let (x, y) = (at.0 / self.scale, at.1 / self.scale + scroll);
        let mut pointer = Pointer::touch(id, x, y).at_time(self.now());
        if let Some(f) = force {
            pointer = pointer.with_pressure(f);
        }
        let button = Button::Primary;
        let r = match phase {
            TouchPhase::Started => self.doc.input(User::FIRST, PageInput::PointerDown { pointer, button }),
            TouchPhase::Moved => self.doc.input(User::FIRST, PageInput::PointerMove(pointer)),
            TouchPhase::Ended => self.doc.input(User::FIRST, PageInput::PointerUp { pointer, button }),
            TouchPhase::Cancelled => self.doc.input(User::FIRST, PageInput::PointerCancel(pointer)),
        };
        if self
            .doc
            .pointers(User::FIRST)
            .all(|(p, _)| p.kind != PointerKind::Touch)
        {
            self.touch_scroll = None;
        }
        self.respond(r);
    }

    /// A key going down or up: the page takes what moves the focus, acts on it or edits a field, and then what
    /// it types goes in; the window scrolls the page with what's left, and Escape closes it.
    fn key(&mut self, key: &str, code: &str, text: Option<&str>, down: bool, repeat: bool) {
        let m = self.modifiers;
        let mods = Modifiers::new(m.shift_key(), m.control_key(), m.alt_key(), m.super_key());
        let event = if down {
            KeyEvent::down(key, code)
        } else {
            KeyEvent::up(key, code)
        };
        let r = self
            .doc
            .input(User::FIRST, PageInput::Key(event.with_mods(mods).repeated(repeat)));
        // Text comes after its key, unless the key was a shortcut or is part of an input method's composition
        // (which commits its own).
        let typed = text.filter(|t| {
            down && !mods.shortcut() && !self.composing && key != "Process" && !t.chars().any(char::is_control)
        });
        if let Some(text) = typed {
            let typed = self.doc.input(User::FIRST, PageInput::Text(text));
            self.respond(typed);
        }
        if down && !r.taken && typed.is_none() {
            let h = self.height();
            let page = (self.page_height - h).max(0.0);
            let shift = mods.shift;
            self.scroll = match key {
                "Escape" => {
                    self.exit = true;
                    return;
                }
                "ArrowUp" => self.scroll - LINE,
                "ArrowDown" => self.scroll + LINE,
                "PageUp" => self.scroll - PAGE * h,
                "PageDown" => self.scroll + PAGE * h,
                " " if shift => self.scroll - PAGE * h,
                " " => self.scroll + PAGE * h,
                "Home" => 0.0,
                "End" => page,
                _ => self.scroll,
            };
            self.scrolled();
        }
        self.respond(r);
    }

    /// Takes in what an input did: prints what's the window's to act on, scrolls to
    /// what was focused and scrolls the page by what nothing on it took.
    fn respond(&mut self, r: Response) {
        let doc = &self.doc;
        match r.outcome {
            KeyOutcome::Activated(n) => println!("activated {}", doc.selector(n)),
            KeyOutcome::Edited(n) => println!("edited {}: {:?}", doc.selector(n), doc.value(n).unwrap_or("")),
            KeyOutcome::Submitted(n) => println!("submitted {}: {:?}", doc.selector(n), doc.value(n).unwrap_or("")),
            KeyOutcome::Focused(n) => {
                // The page scrolls as little as shows it.
                let h = self.height();
                if let Some(r) = self.doc.element_rect(n) {
                    if r.y < self.scroll {
                        self.scroll = r.y;
                    } else if r.bottom() > self.scroll + h {
                        self.scroll = (r.bottom() - h).min(r.y);
                    }
                }
                self.scrolled();
            }
            _ => {}
        }
        if r.unscrolled.1 != 0.0 {
            self.scroll += r.unscrolled.1;
            self.scrolled();
        }
        if r.taken || r.outcome != KeyOutcome::Ignored {
            self.redraw = true;
        }
    }

    /// The page scrolled (or may have): it's kept in bounds, and the mouse is over whatever scrolled under it.
    fn scrolled(&mut self) {
        self.clamp_scroll();
        self.redraw = true;
        if self.touch_scroll.is_none()
            && let Some(p) = self.mouse()
        {
            self.doc.input(User::FIRST, PageInput::PointerMove(p));
        }
    }

    fn wheel(&mut self, delta: MouseScrollDelta) {
        let scale = self.scale;
        // The system's deltas are positive up; the page's, down.
        let (dx, dy) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (-x * LINE, -y * LINE),
            MouseScrollDelta::PixelDelta(p) => (-p.x as f32 / scale, -p.y as f32 / scale),
        };
        // The innermost scroll container under the pointer that can move takes the wheel, or else the page does.
        let r = self.doc.input(User::FIRST, PageInput::Wheel { dx, dy });
        self.respond(r);
    }

    /// Tells the window what the page wants of it: the system's input method on (and where its caret is, for
    /// the candidates) while a field is being typed into, and the pointer's cursor.
    fn sync_window(&mut self) {
        let typing = self.doc.text_input(User::FIRST).map(|t| {
            let s = self.scale;
            let c = t.caret;
            let area = (
                (c.x * s).round() as i32,
                ((c.y - self.scroll) * s).round() as i32,
                (c.w * s).ceil().max(1.0) as u32,
                (c.h * s).ceil().max(1.0) as u32,
            );
            (t.kind != FieldKind::Password, area)
        });
        let cursor = self.doc.cursor(User::FIRST);
        let Some(window) = &self.window else { return };
        if typing != self.asked_ime {
            let (was, now) = (self.asked_ime.map(|t| t.0), typing.map(|t| t.0));
            if was != now {
                window.set_ime_allowed(now == Some(true));
                if now.is_some() {
                    window.set_ime_purpose(if now == Some(true) {
                        ImePurpose::Normal
                    } else {
                        ImePurpose::Password
                    });
                }
            }
            if let Some((true, (x, y, w, h))) = typing {
                window.set_ime_cursor_area(PhysicalPosition::new(x, y), PhysicalSize::new(w, h));
            }
            self.asked_ime = typing;
        }
        if cursor != self.shown_cursor {
            if cursor == "none" {
                window.set_cursor_visible(false);
            } else {
                window.set_cursor_visible(true);
                window.set_cursor(cursor.parse::<CursorIcon>().unwrap_or_default());
            }
            self.shown_cursor.clear();
            self.shown_cursor.push_str(cursor);
        }
    }

    fn clamp_scroll(&mut self) {
        self.scroll = self.scroll.clamp(0.0, (self.page_height - self.height()).max(0.0));
    }
}

/// The window with everything on its thread.
struct App {
    page: Page,
    /// The app building the page from Rust, if there is one, once it's made.
    app: Option<FrameFn>,
    gfx: Option<Gfx>,
    /// The display list on the GPU, in device pixels, and the scale it was made at.
    list: ScaledList,
    error: Option<String>,
}

impl App {
    /// Brings the frame up to date and uploads what changed: nothing when nothing did, the changed instances
    /// after a paint-only change, the whole list otherwise.
    fn prepare(&mut self) {
        let Some(g) = &mut self.gfx else { return };
        let page = &mut self.page;
        if std::mem::take(&mut page.reloaded) {
            self.list.forget();
            g.renderer.forget_glyphs();
        }
        let damage = page.update(&mut self.app);
        let scale = page.scale;
        let frame = page.doc.current().expect("a frame after an update");
        match self.list.update(&frame.display_list, &damage, scale) {
            // Running transitions move with the clock alone.
            ListChange::Time(t) => g.renderer.set_time(t),
            ListChange::Patch(list, ranges) => {
                g.renderer
                    .patch(&g.device, &g.queue, list, ranges, page.doc.engine_mut());
            }
            ListChange::Splice(list, edit) => {
                g.renderer
                    .splice(&g.device, &g.queue, list, edit, page.doc.engine_mut());
            }
            ListChange::Full(list) => g.renderer.prepare(&g.device, &g.queue, list, page.doc.engine_mut()),
        }
        page.doc.give_back_damage(damage);
    }

    /// Draws a frame and asks for the next: the page is drawn every frame, as a game draws, paced by the
    /// surface's vsync. A frame where nothing changed uploads nothing.
    fn draw(&mut self) {
        self.prepare();
        let Some(g) = &mut self.gfx else { return };
        g.present(self.page.view());
        g.window.request_redraw();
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
                self.page.window = Some(g.window.clone());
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

mod clipboard;
mod density;
mod gfx;
mod input;
mod pipeline;

#[cfg(test)]
mod tests;
