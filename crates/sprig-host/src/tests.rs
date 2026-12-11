//! The page's thread, driven as the window's thread drives it, with a mirror standing in for the render thread.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;

use sprig_document::Mirror;

use super::*;
use crate::pipeline::{Frame, ToPage, page_thread};

const PAGE: &str = r#"<html><head><style>
    body { margin: 0; font-size: 14px }
    .card { height: 300px; margin: 8px; padding: 12px; background: #eee }
    .card:hover { background: #ddf }
</style></head><body>
    <div class="card" id="a">First</div>
    <div class="card" id="b">Second</div>
    <div class="card" id="c">Third</div>
</body></html>"#;

const SIZE: (u32, u32) = (480, 300);
const SCALE: f32 = 1.5;

/// The page's thread and the ends of its channels the window's and the render thread's would hold.
struct Pipeline {
    inbox: Sender<ToPage>,
    frames: Receiver<Frame>,
    thread: JoinHandle<()>,
    mirror: Mirror,
}

impl Pipeline {
    fn start() -> Pipeline {
        let mut page = Page::new(
            PathBuf::from("no such directory/page.html"),
            Options::default(),
            Document::from_html("page.html", PAGE),
        );
        // The window opens: its size comes first, as `Gfx::opened` sends it.
        page.input(Input::Resized {
            size: SIZE,
            scale: SCALE,
            density: ScreenDensity::UNKNOWN,
        });
        let (inbox, page_inbox) = mpsc::channel();
        let (send, frames) = mpsc::channel();
        let thread = std::thread::spawn(move || page_thread(page, &page_inbox, &send));
        Pipeline {
            inbox,
            frames,
            thread,
            mirror: Mirror::new(),
        }
    }

    fn send(&self, input: Input) {
        self.inbox.send(ToPage::Input(input)).unwrap();
    }

    /// The next frame, applied to the mirror and handed back as the render thread does.
    fn frame(&mut self) -> (bool, View) {
        let frame = self.frames.recv_timeout(Duration::from_secs(20)).expect("a frame");
        if frame.fresh {
            self.mirror = Mirror::new();
        }
        self.mirror.apply(&frame.delta);
        let full = frame.delta.is_full();
        self.inbox.send(ToPage::Spare(frame.delta)).unwrap();
        (full, frame.view)
    }

    /// The next frame that changes something (frames recorded before the input came in are empty), as
    /// [`Pipeline::frame`].
    fn changed(&mut self, view: View) -> (bool, View) {
        for _ in 0..100 {
            let frame = self.frames.recv_timeout(Duration::from_secs(20)).expect("a frame");
            if frame.fresh {
                self.mirror = Mirror::new();
            }
            self.mirror.apply(&frame.delta);
            let full = frame.delta.is_full();
            let moved = full || !frame.delta.ranges().is_empty() || frame.view != view;
            self.inbox.send(ToPage::Spare(frame.delta)).unwrap();
            if moved {
                return (full, frame.view);
            }
        }
        panic!("nothing changed");
    }

    /// Whether the next frame changes nothing: the page thread records one each time a delta comes back, as
    /// hosts draw every frame, and when nothing changed it's empty.
    fn unchanged(&mut self) -> bool {
        let frame = self.frames.recv_timeout(Duration::from_secs(20)).expect("a frame");
        let empty = !frame.fresh && !frame.delta.is_full() && frame.delta.ranges().is_empty();
        self.mirror.apply(&frame.delta);
        self.inbox.send(ToPage::Spare(frame.delta)).unwrap();
        empty
    }

    fn quiet(&self) -> bool {
        matches!(
            self.frames.recv_timeout(Duration::from_millis(300)),
            Err(RecvTimeoutError::Timeout)
        )
    }
}

/// The page as a document of the test's own draws it after the same changes: the mirror must match.
fn check(mirror: &Mirror, reference: &mut Document) {
    let viewport = Viewport {
        width: SIZE.0 as f32 / SCALE,
        height: SIZE.1 as f32 / SCALE,
        auto_height: true,
    };
    reference.update(viewport);
    let want = reference.current().unwrap().display_list.scaled(SCALE);
    let mut have = mirror.list.clone();
    // The page's clock runs from when the thread started; nothing here animates.
    have.time = want.time;
    assert!(have == want, "the mirror isn't the page's display list");
}

#[test]
fn the_page_thread_sends_what_changed_in_each_frame() {
    let mut pipe = Pipeline::start();
    let mut reference = Document::from_html("page.html", PAGE);

    let (full, view) = pipe.frame();
    assert!(full, "the first frame is the whole list");
    assert_eq!(view, (SIZE, (0.0, 0.0)));
    check(&pipe.mirror, &mut reference);
    assert!(pipe.unchanged(), "nothing changed, so the next frame is empty");

    // The pointer moves onto the second card: a hover color, so a patch.
    let b = reference.element_by_id("b").unwrap();
    let at = reference.element_rect(b).unwrap();
    pipe.send(Input::Cursor(Some(((at.x + 4.0) * SCALE, (at.y + 4.0) * SCALE))));
    let (full, _) = pipe.changed(view);
    assert!(!full, "a hover color patches");
    reference.set_hovered(User::FIRST, Some(b));
    check(&pipe.mirror, &mut reference);

    // Modifiers alone change nothing on the page.
    pipe.send(Input::Modifiers(ModifiersState::SHIFT));
    assert!(pipe.unchanged(), "a modifier key draws nothing");

    // The system asks for the window again (it was uncovered, say): a frame with nothing in it, to present.
    pipe.send(Input::Redraw);
    let (full, _) = pipe.frame();
    assert!(!full, "nothing changed, so nothing is uploaded");
    check(&pipe.mirror, &mut reference);

    // The wheel scrolls the page: the view moves, and the pointer, still where it was on the window, is over
    // whatever scrolled under it.
    pipe.send(Input::Wheel(MouseScrollDelta::LineDelta(0.0, -2.0)));
    let (_, view) = pipe.changed(view);
    assert_eq!(view, (SIZE, (0.0, (2.0 * LINE * SCALE).round())));
    let under = reference.hit_test(at.x + 4.0, at.y + 4.0 + 2.0 * LINE);
    reference.set_hovered(User::FIRST, under);
    check(&pipe.mirror, &mut reference);

    // A bigger window: a new layout at the new size, the same list or not, and the view follows.
    let bigger = (640, 300);
    pipe.send(Input::Resized {
        size: bigger,
        scale: SCALE,
        density: ScreenDensity::UNKNOWN,
    });
    let (_, view) = pipe.changed(view);
    assert_eq!(view.0, bigger);

    // Escape with no field to leave closes the window: the page's thread ends.
    pipe.send(Input::Key {
        key: "Escape".to_owned(),
        code: "Escape".to_owned(),
        text: None,
        down: true,
        repeat: false,
    });
    pipe.thread.join().unwrap();
}

#[test]
fn the_page_thread_waits_for_the_render_thread() {
    let mut pipe = Pipeline::start();
    // Two frames in flight and none handed back: the page's thread waits rather than queue more.
    let first = pipe.frames.recv_timeout(Duration::from_secs(20)).expect("a frame");
    for y in [10.0, 200.0, 400.0] {
        pipe.send(Input::Cursor(Some((20.0, y))));
    }
    let second = pipe
        .frames
        .recv_timeout(Duration::from_secs(20))
        .expect("a second frame");
    assert!(pipe.quiet(), "no third frame before a delta comes back");
    // The render thread takes both in, in order, and hands them back: the page sends what's still changed.
    pipe.mirror.apply(&first.delta);
    pipe.mirror.apply(&second.delta);
    pipe.inbox.send(ToPage::Spare(first.delta)).unwrap();
    pipe.inbox.send(ToPage::Spare(second.delta)).unwrap();
    pipe.inbox.send(ToPage::Close).unwrap();
    pipe.thread.join().unwrap();
}
