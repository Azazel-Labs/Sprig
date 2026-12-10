//! The pages the playground offers and the files they link to, built in. Shared by `sprig playground` and the
//! web build of it, which includes this file.
//!
//! Some pages come with Rust: effects they name in CSS, or an app that builds their UI ([`App`]). Its source is
//! built in too, for the playground to show beside the markup.

use sprig::Document;

// Relative to this file's folder in both crates that include it.
#[path = "../../../examples/rust/editor_demo.rs"]
mod editor_demo;
#[path = "../../../examples/rust/gallery_demo.rs"]
mod gallery_demo;
#[path = "../../../examples/rust/im_demo.rs"]
mod im_demo;
#[path = "../../../examples/rust/menu_demo.rs"]
mod menu_demo;
#[path = "../../../examples/rust/orbit.rs"]
mod orbit;
#[path = "../../../examples/rust/sparkle.rs"]
mod sparkle;
#[path = "../../../examples/rust/widgets_demo.rs"]
mod widgets_demo;

/// The pages the sample menu offers, by file name, in menu order. One built all from Rust has no markup.
pub const SAMPLES: &[(&str, &str)] = &[
    ("im.rs", ""),
    ("widgets.rs", ""),
    ("both.rs", ""),
    ("editor.rs", ""),
    ("gallery.rs", ""),
    ("effects.html", include_str!("../../../examples/effects.html")),
    ("flex-cards.html", include_str!("../../../examples/flex-cards.html")),
    (
        "grid-dashboard.html",
        include_str!("../../../examples/grid-dashboard.html"),
    ),
    ("text-styles.html", include_str!("../../../examples/text-styles.html")),
    ("decoration.html", include_str!("../../../examples/decoration.html")),
    ("transforms.html", include_str!("../../../examples/transforms.html")),
    ("animation.html", include_str!("../../../examples/animation.html")),
    ("stress.html", include_str!("../../../examples/stress.html")),
    ("dashboard.html", include_str!("../../../examples/dashboard.html")),
    ("clips.html", include_str!("../../../examples/clips.html")),
    ("text.html", include_str!("../../../examples/text.html")),
    ("loader.html", include_str!("../../../examples/loader.html")),
    ("input.html", include_str!("../../../examples/input.html")),
    ("drag.html", include_str!("../../../examples/drag.html")),
    ("inline.html", include_str!("../../../examples/inline.html")),
];

/// The Rust behind a page, as `(file name, source)`: the app that builds it, or the effects it names.
pub fn sources(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        "im.rs" => &[("im_demo.rs", include_str!("../../../examples/rust/im_demo.rs"))],
        "widgets.rs" => &[(
            "widgets_demo.rs",
            include_str!("../../../examples/rust/widgets_demo.rs"),
        )],
        "both.rs" => &[("menu_demo.rs", include_str!("../../../examples/rust/menu_demo.rs"))],
        "editor.rs" => &[("editor_demo.rs", include_str!("../../../examples/rust/editor_demo.rs"))],
        "gallery.rs" => &[(
            "gallery_demo.rs",
            include_str!("../../../examples/rust/gallery_demo.rs"),
        )],
        "effects.html" => &[
            ("lightning.rs", include_str!("../../sprig-fx/src/lightning.rs")),
            ("orbit.rs", include_str!("../../../examples/rust/orbit.rs")),
            ("sparkle.rs", include_str!("../../../examples/rust/sparkle.rs")),
            ("register.rs", REGISTER),
        ],
        _ => &[],
    }
}

/// How the playground registers its effects, shown with them.
const REGISTER: &str = r#"// An app registers each effect once, under the name pages use in CSS (`effect: orbit`), and gives the
// registry to its documents. The playground does this for every page:
let mut effects = Effects::new();
effects.register("lightning", Lightning::default());
effects.register("orbit", Orbit);
effects.register("sparkle", Sparkle);
doc.set_effects(effects);
"#;

/// Which heading of the sample menu a page is under.
pub fn group(name: &str) -> &'static str {
    match name {
        "im.rs" | "widgets.rs" | "both.rs" | "editor.rs" | "gallery.rs" => "Built from Rust",
        "effects.html" => "Effects",
        _ => "Pages",
    }
}

/// The document for page `name`: an empty [`Document::new`] for one built all from Rust, with no markup.
pub fn document(name: &str, html: &str) -> Document {
    if html.trim().is_empty() {
        Document::new()
    } else {
        Document::from_html(name, html)
    }
}

/// An app that builds a page's UI from Rust and runs with it, frame by frame.
pub trait App {
    /// Called every frame before the page's update, with the page's time in seconds: handles what the user did
    /// since the last frame, and builds or changes the UI.
    fn frame(&mut self, doc: &mut Document, time: f64);
}

/// Mounts the app that goes with page `name` on `doc`, if it has one. Those with no markup take the whole page.
pub fn app(name: &str, doc: &mut Document) -> Option<Box<dyn App>> {
    match name {
        "im.rs" => Some(Box::new(im_demo::ImDemo::new(doc))),
        "widgets.rs" => Some(Box::new(widgets_demo::WidgetsDemo::new(doc))),
        "both.rs" => Some(Box::new(menu_demo::MenuDemo::new(doc))),
        "editor.rs" => Some(Box::new(editor_demo::EditorDemo::new(doc))),
        "gallery.rs" => Some(Box::new(gallery_demo::GalleryDemo::new(doc))),
        _ => None,
    }
}

/// The files pages can link to by name: style sheets and animations.
pub const FILES: &[(&str, &str)] = &[
    ("dashboard.css", include_str!("../../../examples/dashboard.css")),
    ("loader.json", include_str!("../../../examples/loader.json")),
    ("reveal.json", include_str!("../../../examples/reveal.json")),
];

/// The samples as JSON, `[["name", "markup", "group", [["file", "source"], ...]], ...]` in menu order, with their
/// style sheets inlined and safe to put in a script element.
pub fn samples_json() -> String {
    let mut json = String::from("[");
    for (i, (name, html)) in SAMPLES.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        let files: Vec<String> = sources(name)
            .iter()
            .map(|(file, text)| format!("[{},{}]", json_string(file), json_string(text)))
            .collect();
        json.push_str(&format!(
            "[{},{},{},[{}]]",
            json_string(name),
            json_string(&inline_links(html)),
            json_string(group(name)),
            files.join(",")
        ));
    }
    json.push(']');
    // `</` can't appear in a script element's text.
    json.replace("</", "<\\/")
}

/// `html` with each `<link rel="stylesheet" href="...">` to a built-in file replaced by a `style` element
/// holding it, so the sample's styles can be edited along with its markup.
pub fn inline_links(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    const OPEN: &str = "<link rel=\"stylesheet\" href=\"";
    while let Some(at) = rest.find(OPEN) {
        let after = &rest[at + OPEN.len()..];
        let Some(end) = after.find("\">") else { break };
        let href = &after[..end];
        let Some((_, css)) = FILES.iter().find(|(name, _)| *name == href) else {
            out.push_str(&rest[..at + OPEN.len()]);
            rest = after;
            continue;
        };
        out.push_str(&rest[..at]);
        out.push_str("<style>\n");
        out.push_str(css);
        out.push_str("</style>");
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// The effects the playground's pages can name in CSS: `effect: lightning`, `effect: orbit`, `effect: sparkle`.
pub fn effects() -> sprig::fx::effect::Effects {
    let mut effects = sprig::fx::effect::Effects::new();
    effects.register("lightning", sprig::fx::lightning::Lightning::default());
    effects.register("orbit", orbit::Orbit);
    effects.register("sparkle", sparkle::Sparkle);
    effects
}

/// A file built into the playground that pages can link to.
pub fn file(name: &str) -> Result<&'static str, String> {
    FILES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, text)| *text)
        .ok_or_else(|| {
            let names: Vec<&str> = FILES.iter().map(|(n, _)| *n).collect();
            format!("the playground has no file `{name}`; it has {}", names.join(", "))
        })
}

pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
