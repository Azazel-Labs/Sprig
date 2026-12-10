//! A game editor built with immediate mode: a menu bar, a toolbar, the scene's hierarchy on the left, an
//! inspector on the right, the viewport between them, a log under them and a status bar. The panes split by bars
//! that drag. Pick a flavor (the look: dark editor, light editor, app, HUD...) from the toolbar or the View menu;
//! a flavor is one style sheet of tokens, swapped.
//!
//! The scene is plain Rust data. The hierarchy's arrow keys move through it, a right click on an entity opens its
//! menu, and the inspector's number fields drag sideways or take typing when clicked.

use sprig::Document;
use sprig::components::icons;
use sprig::im::{Context, DragSpec, Flavor, Level, Ui, set_flavor};

/// The demo's own styles: the viewport and what's drawn in it. Everything else is the components' theme.
const CSS: &str = "
.viewport {
  flex: 1;
  position: relative;
  overflow: hidden;
  background:
    repeating-linear-gradient(0deg, transparent 0 31px, var(--sp-line) 31px 32px),
    repeating-linear-gradient(90deg, transparent 0 31px, var(--sp-line) 31px 32px),
    var(--sp-field);
}
.viewport.nogrid { background: var(--sp-field); }
.entity {
  position: absolute;
  border: 1px solid var(--sp-line-strong);
  border-radius: var(--sp-radius-small);
  color: var(--sp-strong);
  font-size: var(--sp-font-small);
  padding: 2px 4px;
}
.entity.on { border-color: var(--sp-accent); box-shadow: 0 0 0 2px var(--sp-accent-soft); }
.entity.hidden { opacity: 0.35; }
.gizmo { position: absolute; left: 8px; bottom: 8px; color: var(--sp-muted); font-size: var(--sp-font-small); }
";

/// What an entity is: its icon in the hierarchy.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Group,
    Camera,
    Light,
    Mesh,
    Sound,
}

impl Shape {
    /// The hierarchy icon, an inline svg.
    fn icon(self) -> &'static str {
        match self {
            Shape::Group => icons::GROUP,
            Shape::Camera => icons::CAMERA,
            Shape::Light => icons::LIGHT,
            Shape::Mesh => icons::CUBE,
            Shape::Sound => icons::SOUND,
        }
    }

    /// The glyph drawn on the viewport.
    fn glyph(self) -> &'static str {
        match self {
            Shape::Group => "■",
            Shape::Camera => "●",
            Shape::Light => "☀",
            Shape::Mesh => "◆",
            Shape::Sound => "♪",
        }
    }
}

/// How an entity casts shadows: a picker in the inspector.
#[derive(Clone, Copy, PartialEq)]
enum Shadows {
    Off,
    Hard,
    Soft,
}

const SHADOWS: &[(Shadows, &str)] = &[(Shadows::Off, "Off"), (Shadows::Hard, "Hard"), (Shadows::Soft, "Soft")];

struct Entity {
    name: String,
    shape: Shape,
    parent: Option<usize>,
    position: [f32; 3],
    rotation: [f32; 3],
    scale: [f32; 3],
    visible: bool,
    shadows: Shadows,
    tint: [f32; 4],
    layer: i32,
}

/// The tools of the toolbar.
#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Move,
    Rotate,
    Scale,
}

pub struct EditorDemo {
    im: Context,
    ed: Editor,
}

/// What the editor shows and edits.
struct Editor {
    flavor: Flavor,
    scene: Vec<Entity>,
    selected: Option<usize>,
    filter: String,
    tool: Tool,
    playing: bool,
    grid: bool,
    snap: bool,
    left: f32,
    right: f32,
    bottom: f32,
    tab: usize,
    log: Vec<(Level, String)>,
    frames: u64,
    last: f64,
}

const FLAVORS: &[(Flavor, &str)] = &[
    (Flavor::Editor, "Editor"),
    (Flavor::EditorLight, "Editor light"),
    (Flavor::App, "App"),
    (Flavor::AppDark, "App dark"),
    (Flavor::Hud, "HUD"),
    (Flavor::Base, "Base"),
];

impl EditorDemo {
    /// Takes over the page: an empty [`Document::new`] is all it needs.
    pub fn new(doc: &mut Document) -> EditorDemo {
        let im = Context::new(doc);
        doc.set_stylesheet("editor-demo", CSS);
        let flavor = Flavor::Editor;
        set_flavor(doc, flavor);
        let entity = |name: &str, shape, parent, position| Entity {
            name: name.into(),
            shape,
            parent,
            position,
            rotation: [0.0; 3],
            scale: [1.0; 3],
            visible: true,
            shadows: Shadows::Soft,
            tint: [1.0; 4],
            layer: 0,
        };
        let scene = vec![
            entity("World", Shape::Group, None, [0.0; 3]),
            entity("Main camera", Shape::Camera, Some(0), [40.0, 30.0, -10.0]),
            entity("Sun", Shape::Light, Some(0), [260.0, 24.0, 50.0]),
            entity("Player", Shape::Group, Some(0), [120.0, 160.0, 0.0]),
            entity("Body", Shape::Mesh, Some(3), [130.0, 190.0, 0.0]),
            entity("Footsteps", Shape::Sound, Some(3), [170.0, 230.0, 0.0]),
            entity("Crates", Shape::Group, None, [0.0; 3]),
            entity("Crate A", Shape::Mesh, Some(6), [300.0, 200.0, 0.0]),
            entity("Crate B", Shape::Mesh, Some(6), [360.0, 260.0, 0.0]),
        ];
        let log = vec![
            (Level::Info, "Editor started.".to_string()),
            (Level::Info, "Scene \"Courtyard\" loaded: 9 entities.".to_string()),
            (Level::Warn, "Crate B has no collider.".to_string()),
            (Level::Debug, "Shaders compiled in 41 ms.".to_string()),
        ];
        let ed = Editor {
            flavor,
            scene,
            selected: Some(3),
            filter: String::new(),
            tool: Tool::Move,
            playing: false,
            grid: true,
            snap: false,
            left: 0.2,
            right: 0.7,
            bottom: 0.74,
            tab: 0,
            log,
            frames: 0,
            last: 0.0,
        };
        EditorDemo { im, ed }
    }

    /// Builds the frame: called once per frame, before the page's update.
    pub fn frame(&mut self, doc: &mut Document, time: f64) {
        let ed = &mut self.ed;
        ed.frames += 1;
        let dt = (time - ed.last).clamp(0.0, 0.1) as f32;
        ed.last = time;
        if ed.playing
            && let Some(player) = ed.scene.iter_mut().find(|e| e.name == "Player")
        {
            // Playing moves the player around the courtyard.
            let t = time as f32;
            player.position[0] = 160.0 + (t * 0.9).cos() * 90.0;
            player.position[1] = 150.0 + (t * 0.9).sin() * 50.0;
            player.rotation[1] = (player.rotation[1] + dt * 90.0) % 360.0;
        }
        let flavor = ed.flavor;
        self.im.frame(doc, |ui| self.ed.build(ui));
        if self.ed.flavor != flavor {
            set_flavor(doc, self.ed.flavor);
        }
    }
}

impl Editor {
    fn build(&mut self, ui: &mut Ui<'_>) {
        ui.app(|ui| {
            self.menus(ui);
            self.toolbar(ui);
            let (mut left, mut right, mut bottom) = (self.left, self.right, self.bottom);
            ui.split_v("main", &mut bottom, |ui| {
                ui.pane(|ui| {
                    ui.split_h("left", &mut left, |ui| {
                        ui.pane(|ui| self.hierarchy(ui));
                        ui.pane(|ui| {
                            ui.split_h("right", &mut right, |ui| {
                                ui.pane(|ui| self.viewport(ui));
                                ui.pane(|ui| self.inspector(ui));
                            })
                        });
                    })
                });
                ui.pane(|ui| self.console(ui));
            });
            (self.left, self.right, self.bottom) = (left, right, bottom);
            ui.status_bar(|ui| {
                let state = if self.playing { "Playing" } else { "Editing" };
                ui.text(format_args!("{state} · {} entities", self.scene.len()));
                let name = self.selected.map_or("nothing", |i| self.scene[i].name.as_str());
                ui.text(format_args!("Selected: {name}"));
                ui.text(format_args!("Flavor: {}", self.flavor.name()));
            });
        });
    }

    fn menus(&mut self, ui: &mut Ui<'_>) {
        ui.menu_bar(|ui| {
            ui.menu("File", |ui| {
                if ui.menu_item("New scene", "Ctrl+N").clicked() {
                    self.say(Level::Info, "A new scene is a demo away.");
                }
                ui.menu_item("Open…", "Ctrl+O");
                ui.menu("Open recent", |ui| {
                    for name in ["Courtyard", "Dungeon", "Title screen"] {
                        if ui.menu_item(name, "").clicked() {
                            self.say(Level::Info, &format!("Opened \"{name}\"."));
                        }
                    }
                });
                ui.separator();
                if ui.menu_item("Save", "Ctrl+S").clicked() {
                    self.say(Level::Info, "Scene saved.");
                }
            });
            ui.menu("Edit", |ui| {
                ui.menu_item("Undo", "Ctrl+Z");
                ui.menu_item("Redo", "Ctrl+Y");
                ui.separator();
                if ui.menu_item("Duplicate", "Ctrl+D").clicked() {
                    self.duplicate();
                }
                if ui.menu_item("Delete", "Del").clicked() {
                    self.delete();
                }
            });
            ui.menu("View", |ui| {
                ui.menu_check("Grid", "G", &mut self.grid);
                ui.menu_check("Snap to grid", "", &mut self.snap);
                ui.menu("Flavor", |ui| {
                    for &(flavor, name) in FLAVORS {
                        let mut on = self.flavor == flavor;
                        if ui.menu_check(name, "", &mut on).clicked() {
                            self.flavor = flavor;
                        }
                    }
                });
            });
            ui.menu("Help", |ui| {
                if ui.menu_item("About", "").clicked() {
                    self.say(Level::Info, "Sprig editor demo: immediate-mode tool controls.");
                }
            });
        });
    }

    fn toolbar(&mut self, ui: &mut Ui<'_>) {
        ui.toolbar(|ui| {
            for (tool, icon, name) in [
                (Tool::Move, icons::MOVE, "Move"),
                (Tool::Rotate, icons::ROTATE, "Rotate"),
                (Tool::Scale, icons::SCALE, "Scale"),
            ] {
                let r = ui.icon(icon).tool(&format!("##{name}"), self.tool == tool);
                if r.clicked() {
                    self.tool = tool;
                }
                ui.tooltip(&r, name);
            }
            ui.tool_separator();
            let play = ui
                .icon(if self.playing { icons::STOP } else { icons::PLAY })
                .tool("##play", self.playing);
            if play.clicked() {
                self.playing = !self.playing;
                self.say(Level::Info, if self.playing { "Play." } else { "Stopped." });
            }
            ui.tooltip(&play, if self.playing { "Stop" } else { "Play" });
            ui.tool_separator();
            ui.combo_enum("Flavor", &mut self.flavor, FLAVORS);
        });
    }

    fn hierarchy(&mut self, ui: &mut Ui<'_>) {
        ui.panel("Hierarchy", |ui| {
            ui.search("Filter", &mut self.filter);
            ui.tree_view("scene", |ui| {
                for i in 0..self.scene.len() {
                    if self.scene[i].parent.is_none() {
                        self.entity_row(ui, i);
                    }
                }
            });
        });
    }

    /// Entity `i`'s row in the hierarchy, and its children's under it. With a filter, the rows that match and
    /// those holding them.
    fn entity_row(&mut self, ui: &mut Ui<'_>, i: usize) {
        if !self.filter.is_empty() && !self.matches(i) {
            return;
        }
        let kids: Vec<usize> = (0..self.scene.len())
            .filter(|&k| self.scene[k].parent == Some(i))
            .collect();
        let e = &self.scene[i];
        ui.default_open().icon(e.shape.icon());
        let r = ui.tree_item(
            &format!("{}###{i}", e.name),
            self.selected == Some(i),
            kids.is_empty(),
            |ui| {
                for &k in &kids {
                    self.entity_row(ui, k);
                }
            },
        );
        if r.clicked() {
            self.selected = Some(i);
        }
        ui.context_menu(r.node(), |ui| {
            if ui.menu_item("Select", "").clicked() {
                self.selected = Some(i);
            }
            if ui.menu_item("Duplicate", "Ctrl+D").clicked() {
                self.selected = Some(i);
                self.duplicate();
            }
            let mut visible = self.scene[i].visible;
            if ui.menu_check("Visible", "", &mut visible).clicked() {
                self.scene[i].visible = visible;
            }
        });
    }

    /// Whether entity `i` or one under it has the filter in its name.
    fn matches(&self, i: usize) -> bool {
        let needle = self.filter.to_lowercase();
        self.scene[i].name.to_lowercase().contains(&needle)
            || (0..self.scene.len()).any(|k| self.scene[k].parent == Some(i) && self.matches(k))
    }

    fn viewport(&mut self, ui: &mut Ui<'_>) {
        ui.panel("Viewport", |ui| {
            let mut markup = String::new();
            for (i, e) in self.scene.iter().enumerate() {
                if e.shape == Shape::Group {
                    continue;
                }
                let on = if self.selected == Some(i) { " on" } else { "" };
                let hidden = if e.visible { "" } else { " hidden" };
                let [x, y, _] = e.position;
                markup.push_str(&format!(
                    r#"<div class="entity{on}{hidden}" style="left: {x:.0}px; top: {y:.0}px; transform: rotate({:.0}deg)">{} {}</div>"#,
                    e.rotation[1],
                    e.shape.glyph(),
                    escape(&e.name)
                ));
            }
            let tool = match self.tool {
                Tool::Move => "Move",
                Tool::Rotate => "Rotate",
                Tool::Scale => "Scale",
            };
            markup.push_str(&format!(r#"<div class="gizmo">{tool} · {} fps</div>"#, if self.playing { 60 } else { 0 }));
            ui.class(if self.grid { "viewport" } else { "viewport nogrid" }).html(&markup);
        });
    }

    fn inspector(&mut self, ui: &mut Ui<'_>) {
        ui.panel("Inspector", |ui| {
            let Some(i) = self.selected else {
                ui.text("Nothing selected.");
                return;
            };
            let snap = self.snap;
            let e = &mut self.scene[i];
            ui.scope(i, |ui| {
                ui.props(|ui| {
                    ui.prop("Name", |ui| ui.input_text("##name", &mut e.name));
                    ui.prop("Visible", |ui| ui.toggle("##visible", &mut e.visible));
                    ui.prop_group("Transform", |ui| {
                        let step = if snap {
                            DragSpec::default().speed(1.0).decimals(0)
                        } else {
                            DragSpec::default().speed(0.5).decimals(1)
                        };
                        ui.prop("Position", |ui| ui.vec3("##position", &mut e.position, step));
                        ui.prop("Rotation", |ui| {
                            ui.vec3(
                                "##rotation",
                                &mut e.rotation,
                                DragSpec::default().speed(0.5).decimals(1),
                            )
                        });
                        ui.prop("Scale", |ui| {
                            ui.vec3("##scale", &mut e.scale, DragSpec::default().range(0.0, 100.0))
                        });
                    });
                    ui.prop_group("Rendering", |ui| {
                        ui.prop("Shadows", |ui| ui.combo_enum("##shadows", &mut e.shadows, SHADOWS));
                        ui.prop("Tint", |ui| {
                            ui.vec4("##tint", &mut e.tint, DragSpec::default().range(0.0, 1.0))
                        });
                        ui.inspect("Layer", &mut e.layer);
                    });
                });
            });
        });
    }

    fn console(&mut self, ui: &mut Ui<'_>) {
        ui.panel("Console", |ui| {
            ui.tabs("console", &["Log", "Stats"], &mut self.tab);
            if self.tab == 0 {
                ui.log("log", &self.log, |(level, text)| (*level, text.as_str()));
            } else {
                ui.props(|ui| {
                    ui.prop("Frames", |ui| ui.text(self.frames));
                    ui.prop("Entities", |ui| ui.text(self.scene.len()));
                    ui.prop("Log lines", |ui| ui.text(self.log.len()));
                });
            }
        });
    }

    fn say(&mut self, level: Level, text: &str) {
        self.log.push((level, text.to_string()));
    }

    fn duplicate(&mut self) {
        let Some(i) = self.selected else { return };
        let e = &self.scene[i];
        let copy = Entity {
            name: format!("{} copy", e.name),
            shape: e.shape,
            parent: e.parent,
            position: [e.position[0] + 20.0, e.position[1] + 20.0, e.position[2]],
            rotation: e.rotation,
            scale: e.scale,
            visible: e.visible,
            shadows: e.shadows,
            tint: e.tint,
            layer: e.layer,
        };
        self.say(Level::Info, &format!("Duplicated {}.", e.name));
        self.scene.push(copy);
        self.selected = Some(self.scene.len() - 1);
    }

    fn delete(&mut self) {
        let Some(i) = self.selected else { return };
        if self.scene.iter().any(|e| e.parent == Some(i)) {
            self.say(Level::Error, "An entity with children can't be deleted in this demo.");
            return;
        }
        let gone = self.scene.remove(i);
        for e in &mut self.scene {
            e.parent = e.parent.map(|p| if p > i { p - 1 } else { p });
        }
        self.selected = None;
        self.say(Level::Warn, &format!("Deleted {}.", gone.name));
    }
}

/// `text` safe to put in markup.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

impl super::App for EditorDemo {
    fn frame(&mut self, doc: &mut Document, time: f64) {
        EditorDemo::frame(self, doc, time);
    }
}
