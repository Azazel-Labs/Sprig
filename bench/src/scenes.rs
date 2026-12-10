//! What each scene shows, the same for every library.

use std::fmt::Write as _;

use crate::Frames;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// The dashboard, with nothing changing.
    Idle,
    /// The pointer moving from button to button across a grid with hover styles, one button per frame.
    Hover,
    /// A table of numbers that all change every frame.
    LiveNumbers,
    /// The dashboard switching between light and dark themes every frame.
    Restyle,
    /// The dashboard's window changing width every frame.
    Resize,
    /// From nothing to the dashboard's first frame: parsing, fonts, layout, everything. An app starts once, so
    /// this is held to [`STARTUP_BUDGET_US`] rather than raced; every other scene sets each library up first.
    Startup,
    /// A grid of animated spinners (a turning arc that grows and shrinks, and a pulsing dot), a frame of time
    /// apart.
    Spinners,
    /// A list of 10,000 rows in a scrolling box, scrolled further every frame.
    Scrolling,
    /// A list of 1,000,000 rows, scrolled as the 10,000-row one is, with rows only for what's in view: a
    /// virtual list in Sprig, a list clipper in Dear ImGui, `show_rows` in egui.
    LongList,
    /// A feed of 200 rows in a scrolling box: each frame a new row comes in at the top and the oldest leaves
    /// at the bottom. Sprig adds and removes elements; the others keep the rows' text in a ring.
    Feed,
    /// Startup with the dashboard's styles written in `style` attributes instead of a style sheet. Sprig's
    /// only (the others have no style sheets to begin with), and run only when asked for by key.
    InlineStartup,
    /// A grid of cards that each draw a registered lightning effect, a frame of time apart; every 30 frames a
    /// row's cards take a class whose effect inputs transition. Sprig's only, run only when asked for by key.
    Effects,
    /// The playground's animation stress page (`examples/stress.html`), run as the playground runs it: 4,800
    /// tiles, each turning, changing color and breathing, a frame of time apart, with the animation events read
    /// each frame. Sprig's only, run only when asked for by key.
    Stress,
}

pub const SCENES: &[Scene] = &[
    Scene::Idle,
    Scene::Hover,
    Scene::LiveNumbers,
    Scene::Restyle,
    Scene::Resize,
    Scene::Startup,
    Scene::Spinners,
    Scene::Scrolling,
    Scene::LongList,
    Scene::Feed,
];

/// Scenes run only when asked for by key, and only in Sprig: they measure Sprig against itself.
pub const SPRIG_ONLY: &[Scene] = &[Scene::InlineStartup, Scene::Effects, Scene::Stress];

impl Scene {
    pub fn key(self) -> &'static str {
        match self {
            Scene::Idle => "idle",
            Scene::Hover => "hover",
            Scene::LiveNumbers => "live-numbers",
            Scene::Restyle => "restyle",
            Scene::Resize => "resize",
            Scene::Startup => "startup",
            Scene::Spinners => "spinners",
            Scene::Scrolling => "scrolling",
            Scene::LongList => "long-list",
            Scene::Feed => "feed",
            Scene::InlineStartup => "inline-startup",
            Scene::Effects => "effects",
            Scene::Stress => "stress",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Scene::Idle => "Idle",
            Scene::Hover => "Hover",
            Scene::LiveNumbers => "Live numbers",
            Scene::Restyle => "Restyle",
            Scene::Resize => "Resize",
            Scene::Startup => "Startup",
            Scene::Spinners => "Spinners",
            Scene::Scrolling => "Scrolling",
            Scene::LongList => "Long list",
            Scene::Feed => "Feed",
            Scene::InlineStartup => "Inline startup",
            Scene::Effects => "Effects",
            Scene::Stress => "Stress",
        }
    }

    pub fn frames(self) -> Frames {
        match self {
            Scene::Startup | Scene::InlineStartup => Frames { warmup: 2, timed: 20 },
            _ => Frames { warmup: 30, timed: 300 },
        }
    }
}

/// The longest a start from nothing to the first frame may take: two frames at 60 Hz.
pub const STARTUP_BUDGET_US: f64 = 33_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Library {
    Sprig,
    /// Sprig's immediate mode, `sprig-im`.
    SprigIm,
    DearImGui,
    Egui,
}

impl Library {
    pub const ALL: [Library; 4] = [Library::Sprig, Library::SprigIm, Library::DearImGui, Library::Egui];

    pub fn key(self) -> &'static str {
        match self {
            Library::Sprig => "sprig",
            Library::SprigIm => "sprig-im",
            Library::DearImGui => "dear-imgui",
            Library::Egui => "egui",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Library::Sprig => "Sprig",
            Library::SprigIm => "Sprig im",
            Library::DearImGui => "Dear ImGui",
            Library::Egui => "egui",
        }
    }
}

/// The window width every scene starts at, and the one the resize scene alternates with.
pub const WIDTH: f32 = 1600.0;
pub const NARROW: f32 = 1400.0;

/// The dashboard: cards of a label, a value and a button, in a grid. 1,500 cards make about 10,500 nodes in
/// Sprig (an element and a text per label, value and button, and the card).
pub const CARDS: usize = 1500;
pub const CARD_COLUMNS: usize = 10;
/// The window height that shows the whole dashboard, in every library.
pub const DASHBOARD_HEIGHT: f32 = 12_000.0;

/// The hover grid.
pub const BUTTONS: usize = 1000;
pub const BUTTON_COLUMNS: usize = 40;
pub const BUTTONS_HEIGHT: f32 = 1000.0;

/// The live table.
pub const NUMBERS: usize = 1000;
pub const NUMBER_COLUMNS: usize = 20;
pub const NUMBERS_HEIGHT: f32 = 1400.0;

/// The scrolling list: ROWS rows in a box LIST_HEIGHT pixels tall, in a window as tall.
pub const ROWS: usize = 10_000;
pub const LIST_HEIGHT: f32 = 600.0;

/// How far the list is scrolled at frame `i`: 37 pixels a frame, starting over every 40,000.
pub fn scroll_offset(i: usize) -> f32 {
    ((i + 1) * 37 % 40_000) as f32
}

pub fn row_label(i: usize) -> String {
    format!("Row {i}")
}

/// The long list's rows.
pub const LONG_ROWS: usize = 1_000_000;

/// The feed's rows.
pub const FEED_ROWS: usize = 200;

/// [`row_label`], written into `out`.
pub fn row_label_into(i: usize, out: &mut String) {
    out.clear();
    let _ = write!(out, "Row {i}");
}

/// [`value`], written into `out`.
pub fn value_into(i: usize, out: &mut String) {
    out.clear();
    let _ = write!(out, "{}", (i * 7919) % 10_000);
}

/// The spinner grid: each spinner is SPINNER pixels square.
pub const SPINNERS: usize = 100;
pub const SPINNER_COLUMNS: usize = 10;
pub const SPINNER: f32 = 48.0;
pub const SPINNER_GAP: f32 = 8.0;
pub const SPINNERS_HEIGHT: f32 = 600.0;
/// The playground's animation stress page.
pub const STRESS_HTML: &str = include_str!("../../examples/stress.html");
/// The playground's pane, which the stress page is laid out in (it's drawn as tall as it is).
pub const STRESS_PANE: (f32, f32) = (900.0, 700.0);
/// The arc's radius and width, and the dot's radius at rest.
pub const ARC_RADIUS: f32 = 18.0;
pub const ARC_WIDTH: f32 = 4.0;
pub const DOT_RADIUS: f32 = 4.0;

/// The time of frame `i`, in seconds.
/// The effects grid: cards in rows of EFFECT_COLUMNS, each drawing lightning around itself.
pub const EFFECT_CARDS: usize = 48;
pub const EFFECT_COLUMNS: usize = 6;
pub const EFFECTS_HEIGHT: f32 = 900.0;

pub fn effects_html() -> String {
    let mut html = format!(
        r#"<html><head><style>{THEME}
        .grid {{ display: grid; grid-template-columns: repeat({EFFECT_COLUMNS}, 120px); gap: 40px; padding: 30px }}
        .card {{ height: 60px; border-radius: 8px; background: #1c2040; effect: lightning; --lightning-reach: 12px;
                 transition: --lightning-reach 0.4s ease-out, --lightning-color 0.4s linear }}
        .card.hot {{ --lightning-reach: 20px; --lightning-color: #fc6 }}
        </style></head><body><div class="grid">"#
    );
    for _ in 0..EFFECT_CARDS {
        html.push_str(r#"<div class="card"></div>"#);
    }
    html.push_str("</div></body></html>");
    html
}

pub fn spinner_time(i: usize) -> f64 {
    (i + 1) as f64 / 60.0
}

/// A spinner at `t` seconds: the arc's start angle (radians, clockwise from the top, as y grows down), how much of
/// the circle it covers, and the dot's radius. The animation repeats every second.
pub fn spinner(t: f64) -> (f32, f32, f32) {
    let p = t.rem_euclid(1.0) as f32;
    let tri = if p < 0.5 { p * 2.0 } else { 2.0 - p * 2.0 };
    let start = -std::f32::consts::FRAC_PI_2 + p * std::f32::consts::TAU;
    (start, 0.08 + (0.75 - 0.08) * tri, DOT_RADIUS * (1.0 + 0.75 * tri))
}

/// The spinner as a Lottie animation, the same as [`spinner`] draws.
pub const SPINNER_JSON: &str = r##"{"v":"5.7.0","fr":60,"ip":0,"op":60,"w":48,"h":48,"layers":[
  {"ty":4,"ind":1,"ip":0,"op":60,"st":0,
   "ks":{"p":{"a":0,"k":[24,24]},"r":{"a":1,"k":[{"t":0,"s":[0],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},{"t":60,"s":[360]}]}},
   "shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[36,36]}},
     {"ty":"st","c":{"a":0,"k":[0.36,0.36,0.84,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":4},"lc":1,"lj":1},
     {"ty":"tm","s":{"a":0,"k":0},"o":{"a":0,"k":0},"m":1,
      "e":{"a":1,"k":[{"t":0,"s":[8],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},
                      {"t":30,"s":[75],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},{"t":60,"s":[8]}]}}]},
  {"ty":4,"ind":2,"ip":0,"op":60,"st":0,
   "ks":{"p":{"a":0,"k":[24,24]},"s":{"a":1,"k":[{"t":0,"s":[100,100],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},
     {"t":30,"s":[175,175],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},{"t":60,"s":[100,100]}]}},
   "shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[8,8]}},
     {"ty":"fl","c":{"a":0,"k":[0.36,0.36,0.84,1]},"o":{"a":0,"k":100},"r":1}]}]}"##;

/// The spinner grid in Sprig.
pub fn spinners_html() -> String {
    let mut html = format!(
        r#"<html><head><style>{THEME}
        .grid {{ display: grid; grid-template-columns: repeat({SPINNER_COLUMNS}, {SPINNER}px); gap: {SPINNER_GAP}px;
                 padding: {SPINNER_GAP}px }}
        lottie {{ width: {SPINNER}px; height: {SPINNER}px }}
        </style></head><body><div class="grid">"#
    );
    for _ in 0..SPINNERS {
        html.push_str(r#"<lottie src="spinner.json" loop></lottie>"#);
    }
    html.push_str("</div></body></html>");
    html
}

/// Where spinner `k`'s center is, for the immediate-mode libraries.
pub fn spinner_center(k: usize) -> (f32, f32) {
    let step = SPINNER + SPINNER_GAP;
    let (col, row) = ((k % SPINNER_COLUMNS) as f32, (k / SPINNER_COLUMNS) as f32);
    (
        SPINNER_GAP + col * step + SPINNER / 2.0,
        SPINNER_GAP + row * step + SPINNER / 2.0,
    )
}

pub fn label(i: usize) -> String {
    format!("Metric {i}")
}

pub fn value(i: usize) -> String {
    format!("{}", (i * 7919) % 10_000)
}

pub fn button_label(i: usize) -> String {
    format!("B{i}")
}

/// Number `i` of the live table at `frame`, written into `out`.
pub fn live_number(i: usize, frame: usize, out: &mut String) {
    out.clear();
    let v = ((i * 7919 + frame * 104_729) % 100_000) as f64 / 100.0;
    let _ = write!(out, "{v:.2}");
}

const THEME: &str = r#"
    :root { --bg: #f4f5f7; --panel: #ffffff; --text: #1c2030; --muted: #667085; --line: #dde0e8; --accent: #5b5bd6 }
    .dark { --bg: #12141a; --panel: #1b1e27; --text: #e8eaf0; --muted: #8a90a0; --line: #2a2f3c; --accent: #7c5cff }
    body { margin: 0; background: var(--bg); color: var(--text); font-size: 13px }
"#;

/// The dashboard in Sprig.
pub fn dashboard_html() -> String {
    let mut html = format!(
        r#"<html><head><style>{THEME}
        .grid {{ display: grid; grid-template-columns: repeat({CARD_COLUMNS}, 1fr); gap: 8px; padding: 8px }}
        .card {{ background: var(--panel); border: 1px solid var(--line); border-radius: 6px; padding: 8px }}
        .label {{ margin: 0; color: var(--muted); font-size: 11px }}
        .value {{ margin: 2px 0 6px; font-size: 18px; font-weight: 700 }}
        button {{ padding: 2px 8px; border: 1px solid var(--line); border-radius: 4px; background: var(--panel);
                  color: var(--text); font-size: 11px }}
        </style></head><body><div class="grid">"#
    );
    for i in 0..CARDS {
        let _ = write!(
            html,
            r#"<div class="card"><p class="label">{}</p><p class="value">{}</p><button>Open</button></div>"#,
            label(i),
            value(i)
        );
    }
    html.push_str("</div></body></html>");
    html
}

/// The dashboard in Sprig with every style in a `style` attribute, as a page made without a style sheet is.
pub fn inline_dashboard_html() -> String {
    let mut html = format!(
        r#"<html><head><style>{THEME}</style></head><body><div style="display: grid;
        grid-template-columns: repeat({CARD_COLUMNS}, 1fr); gap: 8px; padding: 8px">"#
    );
    for i in 0..CARDS {
        let _ = write!(
            html,
            concat!(
                r#"<div style="background: var(--panel); border: 1px solid var(--line); border-radius: 6px; padding: 8px">"#,
                r#"<p style="margin: 0; color: var(--muted); font-size: 11px">{}</p>"#,
                r#"<p style="margin: 2px 0 6px; font-size: 18px; font-weight: 700">{}</p>"#,
                r#"<button style="padding: 2px 8px; border: 1px solid var(--line); border-radius: 4px; "#,
                r#"background: var(--panel); color: var(--text); font-size: 11px">Open</button></div>"#
            ),
            label(i),
            value(i)
        );
    }
    html.push_str("</div></body></html>");
    html
}

/// The hover grid in Sprig.
pub fn buttons_html() -> String {
    let mut html = format!(
        r#"<html><head><style>{THEME}
        .grid {{ display: grid; grid-template-columns: repeat({BUTTON_COLUMNS}, 1fr); gap: 4px; padding: 8px }}
        button {{ padding: 4px 0; border: 1px solid var(--line); border-radius: 4px; background: var(--panel);
                  color: var(--text); font-size: 11px }}
        button:hover {{ background: #dde3ff; border-color: var(--accent) }}
        </style></head><body><div class="grid">"#
    );
    for i in 0..BUTTONS {
        let _ = write!(html, "<button>{}</button>", button_label(i));
    }
    html.push_str("</div></body></html>");
    html
}

/// The scrolling list in Sprig.
pub fn rows_html() -> String {
    let mut html = format!(
        r#"<html><head><style>{THEME}
        .list {{ height: {LIST_HEIGHT}px; overflow-y: scroll }}
        .row {{ display: flex; justify-content: space-between; padding: 2px 8px; border-bottom: 1px solid var(--line) }}
        </style></head><body><div class="list">"#
    );
    for i in 0..ROWS {
        let _ = write!(
            html,
            r#"<div class="row"><span>{}</span><span>{}</span></div>"#,
            row_label(i),
            value(i)
        );
    }
    html.push_str("</div></body></html>");
    html
}

/// The long list and the feed in Sprig: one row, the template their virtual lists make the rest from.
pub fn long_list_html() -> String {
    format!(
        r#"<html><head><style>{THEME}
        .list {{ height: {LIST_HEIGHT}px; overflow-y: scroll }}
        .row {{ display: flex; justify-content: space-between; padding: 2px 8px; border-bottom: 1px solid var(--line) }}
        </style></head><body><div class="list"><div class="row"><span>Row</span><span>0</span></div></div></body></html>"#
    )
}

/// The live table in Sprig.
pub fn numbers_html() -> String {
    let mut html = format!(
        r#"<html><head><style>{THEME}
        .grid {{ display: grid; grid-template-columns: repeat({NUMBER_COLUMNS}, 1fr); gap: 2px 8px; padding: 8px;
                 font-size: 12px }}
        .n {{ text-align: right }}
        </style></head><body><div class="grid">"#
    );
    let mut v = String::new();
    for i in 0..NUMBERS {
        live_number(i, 0, &mut v);
        let _ = write!(html, r#"<span class="n">{v}</span>"#);
    }
    html.push_str("</div></body></html>");
    html
}
