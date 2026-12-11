//! The pipeline of [`Options::threads`](crate::Options::threads): the window's thread only takes the system's
//! events and passes them on, the page's thread runs the document and records each frame's change, and the render
//! thread uploads it and presents.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::Instant;

use sprig_document::{Damage, FrameDelta, Mirror};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::gfx::{Gfx, View};
use crate::input::Input;
use crate::{DELTAS, POLL, Page};

/// The page's thread was done: it closed the window, or a thread of the pipeline stopped.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Closed;

/// What the page's thread hears: the window's input, a frame delta the render thread is done with, or that the
/// window closed.
pub(crate) enum ToPage {
    Input(Input),
    Spare(FrameDelta),
    Close,
}

/// A frame for the render thread: the change to its mirror, where to draw it, and whether the page was read
/// again (its glyphs are another text engine's).
pub(crate) struct Frame {
    pub(crate) delta: FrameDelta,
    pub(crate) view: View,
    pub(crate) fresh: bool,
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
pub(crate) struct Piped {
    pub(crate) proxy: EventLoopProxy<Closed>,
    /// The page, until the window opens and it goes to its thread.
    pub(crate) page: Option<Page>,
    pub(crate) window: Option<Arc<Window>>,
    pub(crate) inbox: Option<Sender<ToPage>>,
    pub(crate) threads: Vec<JoinHandle<()>>,
    pub(crate) error: Option<String>,
}

impl Piped {
    /// Starts the pipeline for a window that just opened.
    fn start(&mut self, mut page: Page, gfx: Gfx) -> Result<(), String> {
        let (inbox, page_inbox) = mpsc::channel();
        let (frames, render_frames) = mpsc::channel();
        page.window = Some(gfx.window.clone());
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
    pub(crate) fn stop(&mut self) {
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
/// render thread every frame, as fast as the render thread hands deltas back (the display's refresh, through its
/// vsync). A frame where nothing changed records an empty delta: the render thread uploads nothing and presents.
pub(crate) fn page_thread(mut page: Page, inbox: &Receiver<ToPage>, frames: &Sender<Frame>) {
    let mut spares: Vec<FrameDelta> = (0..DELTAS).map(|_| FrameDelta::new()).collect();
    let mut next_poll = Instant::now();
    // The scale the render thread last drew at.
    let mut sent: Option<f32> = None;
    let mut app = None;
    loop {
        let first = if !spares.is_empty() {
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
        let Some(mut delta) = spares.pop() else { continue };
        page.redraw = false;
        let mut damage = page.update(&mut app);
        let view = page.view();
        let fresh = std::mem::take(&mut page.reloaded);
        if sent != Some(page.scale) {
            page.doc.give_back_damage(std::mem::replace(&mut damage, Damage::Full));
        }
        page.doc.record_delta(&damage, page.scale, &mut delta);
        page.doc.give_back_damage(damage);
        if frames.send(Frame { delta, view, fresh }).is_err() {
            return;
        }
        sent = Some(page.scale);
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
            // A splice or patch that can't be made builds whole itself.
            if delta.is_full() {
                gfx.renderer.prepare(&gfx.device, &gfx.queue, list, glyphs);
            } else if let Some(edit) = delta.splice() {
                gfx.renderer.splice(&gfx.device, &gfx.queue, list, edit, glyphs);
            } else {
                gfx.renderer
                    .patch(&gfx.device, &gfx.queue, list, delta.ranges(), glyphs);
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
