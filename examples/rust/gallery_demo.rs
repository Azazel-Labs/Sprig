//! Every tool control, in whichever flavor is picked at the top: buttons and fields, pickers, menus, trees,
//! tabs, splitters, property grids, logs, colors, list boxes and tables. Each section is built with immediate mode, from plain Rust values.

use sprig::Document;
use sprig::components::icons;
use sprig::im::{Column, Context, DragSpec, Flavor, Level, Sort, Ui, set_flavor};

const FLAVORS: &[(Flavor, &str)] = &[
    (Flavor::Editor, "Editor"),
    (Flavor::EditorLight, "Editor light"),
    (Flavor::App, "App"),
    (Flavor::AppDark, "App dark"),
    (Flavor::Hud, "HUD"),
    (Flavor::Base, "Base"),
];

const CSS: &str = "
.gallery {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  grid-auto-rows: 240px;
  gap: 8px;
  padding: 8px;
  overflow: auto;
  flex: 1;
  min-height: 0;
}
.gallery > .sp-panel { height: 240px; border: 1px solid var(--sp-line); border-radius: var(--sp-radius); }
";

#[derive(Clone, Copy, PartialEq)]
enum Quality {
    Low,
    Medium,
    High,
    Ultra,
}

const QUALITIES: &[(Quality, &str)] = &[
    (Quality::Low, "Low"),
    (Quality::Medium, "Medium"),
    (Quality::High, "High"),
    (Quality::Ultra, "Ultra"),
];

const QUALITY_NAMES: [&str; 4] = ["Low", "Medium", "High", "Ultra"];

const FONTS: &[&str] = &[
    "Inter",
    "Roboto",
    "Source Sans",
    "Noto Sans",
    "Fira Sans",
    "IBM Plex Sans",
    "Open Sans",
    "Lato",
    "Merriweather",
    "JetBrains Mono",
    "Cascadia Code",
];

pub struct GalleryDemo {
    im: Context,
    g: Gallery,
}

struct Gallery {
    flavor: Flavor,
    clicks: u32,
    check: bool,
    toggle: bool,
    radio: usize,
    slider: f32,
    speed: f32,
    count: i32,
    position: [f32; 3],
    color: [f32; 4],
    quality: Quality,
    font: usize,
    name: String,
    query: String,
    tab: usize,
    split: f32,
    selected: usize,
    tool: usize,
    log: Vec<(Level, String)>,
    tint: [f32; 3],
    pick: usize,
    picks: Vec<bool>,
    columns: Vec<Column>,
    sort: Sort,
    assets: Vec<(String, &'static str, u32)>,
    asset: Option<usize>,
}

impl GalleryDemo {
    /// Takes over the page: an empty [`Document::new`] is all it needs.
    pub fn new(doc: &mut Document) -> GalleryDemo {
        let im = Context::new(doc);
        doc.set_stylesheet("gallery-demo", CSS);
        set_flavor(doc, Flavor::Editor);
        let log = (0..200)
            .map(|i| {
                let level = [Level::Info, Level::Debug, Level::Info, Level::Warn, Level::Error][i % 5];
                (level, format!("Message {i}"))
            })
            .collect();
        let g = Gallery {
            flavor: Flavor::Editor,
            clicks: 0,
            check: true,
            toggle: false,
            radio: 1,
            slider: 0.4,
            speed: 2.5,
            count: 12,
            position: [1.0, 2.5, -4.0],
            color: [0.9, 0.4, 0.2, 1.0],
            quality: Quality::High,
            font: 0,
            name: "Gallery".into(),
            query: String::new(),
            tab: 0,
            split: 0.45,
            selected: 1,
            tool: 0,
            log,
            tint: [0.3, 0.6, 0.9],
            pick: 2,
            picks: vec![false, true, true, false, false, true],
            columns: vec![
                Column::new("Name", 140.0),
                Column::new("Kind", 80.0),
                Column::new("Size", 70.0),
            ],
            sort: Sort::default(),
            assets: (0..500)
                .map(|i| {
                    let kind = ["Texture", "Mesh", "Sound", "Script"][i % 4];
                    (format!("Asset {i:03}"), kind, (i as u32 * 7919) % 4096)
                })
                .collect(),
            asset: None,
        };
        GalleryDemo { im, g }
    }

    /// Builds the frame: called once per frame, before the page's update.
    pub fn frame(&mut self, doc: &mut Document, _time: f64) {
        let flavor = self.g.flavor;
        self.im.frame(doc, |ui| self.g.build(ui));
        if self.g.flavor != flavor {
            set_flavor(doc, self.g.flavor);
        }
    }
}

impl Gallery {
    fn build(&mut self, ui: &mut Ui<'_>) {
        ui.app(|ui| {
            ui.menu_bar(|ui| {
                ui.menu("Menu", |ui| {
                    ui.menu_item("Item", "Ctrl+I");
                    ui.menu_check("Checked", "", &mut self.check);
                    ui.menu("Submenu", |ui| {
                        ui.menu_item("One", "");
                        ui.menu_item("Two", "");
                    });
                    ui.separator();
                    ui.menu_item("Last", "");
                });
                ui.menu("Flavor", |ui| {
                    for &(flavor, name) in FLAVORS {
                        let mut on = self.flavor == flavor;
                        if ui.menu_check(name, "", &mut on).clicked() {
                            self.flavor = flavor;
                        }
                    }
                });
            });
            ui.toolbar(|ui| {
                for (i, (icon, name)) in [
                    (icons::MOVE, "Move"),
                    (icons::ROTATE, "Rotate"),
                    (icons::SCALE, "Scale"),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = ui.icon(icon).tool(&format!("##{name}"), self.tool == i);
                    if r.clicked() {
                        self.tool = i;
                    }
                    ui.tooltip(&r, name);
                }
                ui.tool_separator();
                ui.tool("Text tool", false);
                ui.tool_separator();
                ui.combo_enum("Flavor", &mut self.flavor, FLAVORS);
            });
            ui.class("gallery").group(|ui| {
                ui.panel("Buttons and toggles", |ui| {
                    if ui.button("Button").clicked() {
                        self.clicks += 1;
                    }
                    ui.text(format_args!("Clicked {} times", self.clicks));
                    ui.checkbox("Checkbox", &mut self.check);
                    ui.toggle("Toggle", &mut self.toggle);
                    ui.row(|ui| {
                        ui.radio("One", &mut self.radio, 0);
                        ui.radio("Two", &mut self.radio, 1);
                        ui.radio("Three", &mut self.radio, 2);
                    });
                    ui.progress(self.slider);
                });
                ui.panel("Numbers", |ui| {
                    ui.slider("Slider", &mut self.slider, 0.0..=1.0);
                    ui.drag(
                        "Drag",
                        &mut self.speed,
                        DragSpec::default().range(0.0, 10.0).decimals(2),
                    );
                    ui.drag_int("Count", &mut self.count, DragSpec::int().range(0.0, 100.0));
                    ui.vec3("Position", &mut self.position, DragSpec::default().decimals(2));
                    ui.vec4(
                        "Color",
                        &mut self.color,
                        DragSpec::default().range(0.0, 1.0).decimals(2),
                    );
                });
                ui.panel("Text and pickers", |ui| {
                    ui.input_text("Name", &mut self.name);
                    ui.search("Search", &mut self.query);
                    ui.combo_enum("Quality", &mut self.quality, QUALITIES);
                    ui.combo("Font", &mut self.font, FONTS);
                    let r = ui.button("Right-click me");
                    ui.context_menu(r.node(), |ui| {
                        ui.menu_item("Cut", "Ctrl+X");
                        ui.menu_item("Copy", "Ctrl+C");
                        ui.menu_item("Paste", "Ctrl+V");
                    });
                });
                ui.panel("Tree", |ui| {
                    ui.tree_view("tree", |ui| {
                        let names = ["Assets", "Textures", "Brick", "Grass", "Sounds", "Steps", "Scripts"];
                        let mut row = |ui: &mut Ui<'_>, i: usize, leaf: bool, kids: &[usize]| {
                            ui.default_open();
                            let r = ui.tree_item(names[i], self.selected == i, leaf, |ui| {
                                for &k in kids {
                                    if ui.tree_item(names[k], self.selected == k, true, |_| {}).clicked() {
                                        self.selected = k;
                                    }
                                }
                            });
                            if r.clicked() {
                                self.selected = i;
                            }
                        };
                        row(ui, 0, true, &[]);
                        row(ui, 1, false, &[2, 3]);
                        row(ui, 4, false, &[5]);
                        row(ui, 6, true, &[]);
                    });
                });
                ui.panel("Tabs and splits", |ui| {
                    ui.tabs("tabs", &["First", "Second", "Third"], &mut self.tab);
                    ui.text(format_args!("Tab {} is open.", self.tab + 1));
                    ui.split_h("split", &mut self.split, |ui| {
                        ui.pane(|ui| ui.text("Left pane"));
                        ui.pane(|ui| ui.text("Right pane"));
                    });
                });
                ui.panel("Property grid", |ui| {
                    ui.props(|ui| {
                        ui.inspect("Name", &mut self.name);
                        ui.inspect("Visible", &mut self.toggle);
                        ui.prop_group("Transform", |ui| {
                            ui.inspect("Position", &mut self.position);
                            ui.inspect("Speed", &mut self.speed);
                        });
                        ui.inspect("Count", &mut self.count);
                    });
                });
                ui.panel("Log", |ui| {
                    ui.log("log", &self.log, |(level, text)| (*level, text.as_str()));
                });
                ui.panel("Colors", |ui| {
                    ui.color("Color", &mut self.color);
                    ui.color3("Tint", &mut self.tint);
                });
                ui.panel("List boxes", |ui| {
                    ui.list_box("One", &mut self.pick, &QUALITY_NAMES);
                    ui.list_box_multi("Many", &mut self.picks, &FONTS[..6]);
                });
                ui.panel("Table", |ui| {
                    let sort = self.sort;
                    let assets = &self.assets;
                    ui.table(
                        "assets",
                        &mut self.columns,
                        &mut self.sort,
                        assets.len(),
                        &mut self.asset,
                        |ui, row, column| {
                            let (name, kind, size) = &assets[row];
                            match column {
                                0 => ui.text(name),
                                1 => ui.text(kind),
                                _ => ui.text(format_args!("{size} KB")),
                            };
                        },
                    );
                    if self.sort != sort
                        && let Some(c) = self.sort.column
                    {
                        let s = self.sort;
                        self.asset = None;
                        self.assets.sort_by(|a, b| {
                            s.order(match c {
                                0 => a.0.cmp(&b.0),
                                1 => a.1.cmp(b.1),
                                _ => a.2.cmp(&b.2),
                            })
                        });
                    }
                });
            });
            ui.status_bar(|ui| {
                ui.text(format_args!("Flavor: {}", self.flavor.name()));
                ui.text("Every control, one style sheet of tokens");
            });
        });
    }
}

impl super::App for GalleryDemo {
    fn frame(&mut self, doc: &mut Document, time: f64) {
        GalleryDemo::frame(self, doc, time);
    }
}
