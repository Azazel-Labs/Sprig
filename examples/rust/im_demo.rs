//! Immediate mode: the whole UI is built from Rust code every frame, as with Dear ImGui. There's no markup and no
//! widget tree to keep in step: plain Rust values hold the state, and a frame that builds the same thing changes
//! nothing on the page. What changed (a label, a bar's fill) is a small edit that the page's own incremental
//! pipeline draws. Drag a window by its title.
//!
//! All a host needs:
//!
//! ```ignore
//! let mut doc = Document::new();
//! let mut demo = ImDemo::new(&mut doc);
//! loop {
//!     // Pass the frame's input to `doc.input`, then:
//!     demo.frame(&mut doc, time);
//!     doc.update(viewport);
//!     // ... and draw `doc.current()`.
//! }
//! ```
//!
//! The widgets are plain elements with `sp-` classes, so CSS can restyle them if you want it to
//! (`doc.set_stylesheet`), but nothing here needs any.

use sprig::Document;
use sprig::im::Context;

/// A member of the party: the state is ordinary Rust.
struct Hero {
    name: &'static str,
    class: &'static str,
    health: f32,
    mana: f32,
}

pub struct ImDemo {
    im: Context,
    party: Vec<Hero>,
    player: String,
    vsync: bool,
    volume: f32,
    quality: u32,
    potions: u32,
    log: Vec<String>,
    frame_ms: Vec<f32>,
    last: f64,
}

impl ImDemo {
    /// Takes over the page: an empty [`Document::new`] is all it needs.
    pub fn new(doc: &mut Document) -> ImDemo {
        let hero = |name, class, health, mana| Hero {
            name,
            class,
            health,
            mana,
        };
        ImDemo {
            im: Context::new(doc),
            party: vec![
                hero("Ayla", "Knight", 0.82, 0.30),
                hero("Brin", "Mage", 0.45, 0.90),
                hero("Cato", "Ranger", 0.67, 0.55),
            ],
            player: "Player One".into(),
            vsync: true,
            volume: 0.6,
            quality: 1,
            potions: 3,
            log: vec!["The party sets out.".into()],
            frame_ms: (0..48).map(|k| made_up_frame_ms(k as f64 / 30.0)).collect(),
            last: 0.0,
        }
    }

    /// Builds the frame: called once per frame, before the page's update.
    pub fn frame(&mut self, doc: &mut Document, time: f64) {
        // The state moves on with time: health ebbs, mana returns, and a made-up frame time is recorded.
        let dt = (time - self.last).clamp(0.0, 0.1) as f32;
        self.last = time;
        for (n, hero) in self.party.iter_mut().enumerate() {
            hero.health = (hero.health - dt * 0.02 * (n + 1) as f32).max(0.0);
            hero.mana = (hero.mana + dt * 0.05).min(1.0);
        }
        self.frame_ms.rotate_left(1);
        *self.frame_ms.last_mut().unwrap() = made_up_frame_ms(time + 1.6);

        let Self {
            im,
            party,
            player,
            vsync,
            volume,
            quality,
            potions,
            log,
            frame_ms,
            ..
        } = self;
        im.frame(doc, |ui| {
            // Where each window starts; dragging moves it from there.
            ui.at(16.0, 16.0).window("Party", |ui| {
                for hero in party.iter_mut() {
                    // A scope keyed by the hero keeps each row's widgets apart.
                    ui.scope(hero.name, |ui| {
                        ui.grid(3, |ui| {
                            ui.text(format_args!("{} · {}", hero.name, hero.class));
                            ui.progress(hero.health);
                            ui.progress(hero.mana);
                        });
                        ui.row(|ui| {
                            let healable = *potions > 0 && hero.health < 1.0;
                            if ui.button("Heal").clicked() && healable {
                                hero.health = (hero.health + 0.35).min(1.0);
                                *potions -= 1;
                                log.push(format!("{} drinks a potion.", hero.name));
                            }
                            if ui.button("Cast").clicked() && hero.mana >= 0.4 {
                                hero.mana -= 0.4;
                                log.push(format!("{} casts a spell.", hero.name));
                            }
                            if hero.health < 0.25 {
                                ui.text("Low health!");
                            }
                        });
                    });
                }
                ui.separator();
                ui.row(|ui| {
                    ui.text(format_args!("Potions: {potions}"));
                    if ui.button("Buy potion").clicked() {
                        *potions += 1;
                        log.push("A potion is bought.".into());
                    }
                });
            });

            ui.at(332.0, 16.0).window("Settings", |ui| {
                ui.input_text("Name", player);
                ui.checkbox("Vsync", vsync);
                ui.slider("Volume", volume, 0.0..=1.0);
                ui.grid(3, |ui| {
                    ui.radio("Low", quality, 0);
                    ui.radio("Medium", quality, 1);
                    ui.radio("High", quality, 2);
                });
                ui.text(format_args!("Hello, {player}: volume {:.0}%", *volume * 100.0));
            });

            ui.at(332.0, 214.0).window("Performance", |ui| {
                let now = *frame_ms.last().unwrap();
                ui.text(format_args!("{now:.1} ms · {:.0} fps", 1000.0 / now));
                ui.plot_lines("Frame time", frame_ms);
                ui.default_open().collapsing("Log", |ui| {
                    // The last few entries; ids by position, so the rows are reused as the log scrolls.
                    for line in log.iter().rev().take(5) {
                        ui.text(line);
                    }
                });
            });
        });
    }
}

/// A frame time for the plot: a wobble around 60 fps, with a hitch now and then.
fn made_up_frame_ms(time: f64) -> f32 {
    let wobble = (time * 3.1).sin() * 1.2 + (time * 7.3).sin() * 0.6;
    let hitch = if (time * 0.7).fract() < 0.03 { 9.0 } else { 0.0 };
    16.4 + (wobble + hitch) as f32
}

impl super::App for ImDemo {
    fn frame(&mut self, doc: &mut Document, time: f64) {
        ImDemo::frame(self, doc, time);
    }
}
