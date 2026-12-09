//! One page, two front ends: a game's menu in retained widgets and a debug overlay in immediate mode, side by
//! side on the same document, reading the same input. Neither is built on the other: each makes its own elements
//! in the page through the same core, and each reads every frame's events, so a click lands wherever it was.
//!
//! The overlay shows what each costs a frame. Immediate mode builds all its widgets every frame, finding them
//! unchanged and changing nothing on the page; the menu runs only the bindings of values written since, none at
//! all in a quiet frame. Drag the overlay's volume slider: it writes the menu's `Var`, and the menu's slider and
//! label follow, a binding or two a frame.
//!
//! The page is built without markup: `create_element` makes the two places they go.

use sprig::css;
use sprig::im::Context;
use sprig::widgets::{Ui, Var, ui};
use sprig::{Document, components};

pub struct MenuDemo {
    menu: Ui,
    overlay: Context,
    volume: Var<f32>,
    runs: Var<u32>,
    /// What each front end cost the last frame, and over the last second.
    bindings: usize,
    built: usize,
    recent: Vec<(usize, usize)>,
    frame_ms: Vec<f32>,
    last: f64,
    paused: bool,
}

impl MenuDemo {
    /// Builds the page: an empty [`Document::new`] is all it needs.
    pub fn new(doc: &mut Document) -> MenuDemo {
        let body = components::body(doc);
        doc.set_class(body, components::ROOT_CLASS, true);
        let place = |doc: &mut Document, id| {
            doc.create_element(body, None, "div", &[("id", id)])
                .expect("the body is an element")
        };
        let (menu_root, overlay_root) = (place(doc, "menu"), place(doc, "overlay"));
        let mut menu = Ui::mount(doc, menu_root).expect("built-in components parse");
        let overlay = Context::mount(doc, overlay_root).expect("built-in components parse");
        doc.set_stylesheet(
            "menu.css",
            css! {
                body.sp-root {
                    --sp-accent: #f0a04b;
                    --sp-accent-soft: rgba(240, 160, 75, 0.25);
                    background: radial-gradient(circle at 30% 20%, #2b2017, #0e0b09);
                }
                #menu, #overlay { position: absolute; top: 0 }
                #menu { left: 0 }
                #overlay { left: 380px }
                #menu > .sp-window { left: 16px; top: 16px; width: 340px }
                .title { font-size: 22px; font-weight: 700; color: #f0a04b; padding: 4px 0 8px }
                .menu-button { display: flex; flex-direction: column; gap: 6px }
                .note { color: #b9a58f }
            },
        );

        let app = menu.root();
        let volume = menu.var(0.6f32);
        let runs = menu.var(0u32);
        let options = menu.var(false);
        let subtitles = menu.var(true);
        let quit = menu.var(false);
        ui! { &mut menu, doc, app; [volume, runs, options, subtitles, quit]
            window("Ember Keep") {
                div.title { text("Ember Keep") }
                div.menu-button {
                    button("New game") => runs.update(|r| *r += 1)
                    button("Options") => options.update(|o| *o = !*o)
                    button("Quit") => quit.set(true)
                }
                if runs.get() > 0 {
                    div.note { text("Run {} started.", runs.get()) }
                }
                if quit.get() {
                    div.note { text("Thanks for playing.") }
                }
                if options.get() {
                    separator()
                    slider("Volume", volume, 0.0..=1.0)
                    checkbox("Subtitles", subtitles)
                    div.note { text("Volume {:.0}%", volume.get() * 100.0) }
                }
            }
        }
        MenuDemo {
            menu,
            overlay,
            volume,
            runs,
            bindings: 0,
            built: 0,
            recent: Vec::new(),
            frame_ms: vec![0.0; 48],
            last: 0.0,
            paused: false,
        }
    }

    /// Runs both front ends for a frame, before the page's update: each reads the frame's events.
    pub fn frame(&mut self, doc: &mut Document, time: f64) {
        let ms = ((time - self.last) * 1000.0).clamp(0.0, 250.0) as f32;
        self.last = time;
        if !self.paused {
            self.frame_ms.rotate_left(1);
            *self.frame_ms.last_mut().expect("never empty") = ms;
        }
        self.recent.push((self.built, self.bindings));
        if self.recent.len() > 60 {
            self.recent.remove(0);
        }
        let (built_s, bindings_s) = self.recent.iter().fold((0, 0), |(a, b), &(x, y)| (a + x, b + y));

        // Immediate mode first: what it writes to the menu's values, the menu shows this same frame.
        let Self {
            menu,
            overlay,
            volume,
            runs,
            bindings,
            built,
            frame_ms,
            paused,
            ..
        } = self;
        overlay.frame(doc, |ui| {
            ui.at(0.0, 16.0).window("Debug", |ui| {
                ui.text(format_args!("{ms:.1} ms · {:.0} fps", 1000.0 / ms.max(0.001)));
                ui.plot_lines("Frame time", frame_ms);
                ui.checkbox("Pause plot", paused);
                ui.separator();
                ui.text("Cost of the last frame");
                ui.text(format_args!("Immediate mode: {built} widgets built"));
                ui.text(format_args!("Widgets: {bindings} bindings run"));
                ui.text("Over the last 60 frames");
                ui.text(format_args!("Immediate mode: {built_s} built"));
                ui.text(format_args!("Widgets: {bindings_s} run"));
                ui.separator();
                let mut v = volume.get();
                if ui.slider("Menu volume", &mut v, 0.0..=1.0).changed() {
                    volume.set(v);
                }
                ui.text(format_args!("Runs started: {}", runs.get()));
            });
        });
        *built = overlay.len();
        *bindings = menu.update(doc);
    }
}

impl super::App for MenuDemo {
    fn frame(&mut self, doc: &mut Document, time: f64) {
        MenuDemo::frame(self, doc, time);
    }
}
