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
    /// From nothing to the dashboard's first frame: parsing, fonts, layout, everything.
    ColdStart,
}

pub const SCENES: &[Scene] = &[
    Scene::Idle,
    Scene::Hover,
    Scene::LiveNumbers,
    Scene::Restyle,
    Scene::Resize,
    Scene::ColdStart,
];

impl Scene {
    pub fn key(self) -> &'static str {
        match self {
            Scene::Idle => "idle",
            Scene::Hover => "hover",
            Scene::LiveNumbers => "live-numbers",
            Scene::Restyle => "restyle",
            Scene::Resize => "resize",
            Scene::ColdStart => "cold-start",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Scene::Idle => "Idle",
            Scene::Hover => "Hover",
            Scene::LiveNumbers => "Live numbers",
            Scene::Restyle => "Restyle",
            Scene::Resize => "Resize",
            Scene::ColdStart => "Cold start",
        }
    }

    pub fn frames(self) -> Frames {
        match self {
            Scene::ColdStart => Frames { warmup: 2, timed: 20 },
            _ => Frames { warmup: 30, timed: 300 },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Library {
    Sprig,
    DearImGui,
    Egui,
}

impl Library {
    pub const ALL: [Library; 3] = [Library::Sprig, Library::DearImGui, Library::Egui];

    pub fn key(self) -> &'static str {
        match self {
            Library::Sprig => "sprig",
            Library::DearImGui => "dear-imgui",
            Library::Egui => "egui",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Library::Sprig => "Sprig",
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
