//! The pages the playground offers and the files they link to, built in. Shared by `sprig playground` and the
//! web build of it, which includes this file.

/// The pages the sample menu offers, by file name.
pub const SAMPLES: &[(&str, &str)] = &[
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
    ("effects.html", include_str!("../../../examples/effects.html")),
];

/// The files pages can link to by name: style sheets and animations.
pub const FILES: &[(&str, &str)] = &[
    ("dashboard.css", include_str!("../../../examples/dashboard.css")),
    ("loader.json", include_str!("../../../examples/loader.json")),
    ("reveal.json", include_str!("../../../examples/reveal.json")),
];

/// The samples as JSON, `[["name", "markup"], ...]` in menu order, with their style sheets inlined and safe to put
/// in a script element.
pub fn samples_json() -> String {
    let mut json = String::from("[");
    for (i, (name, html)) in SAMPLES.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        json.push_str(&format!("[{},{}]", json_string(name), json_string(&inline_links(html))));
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

/// The effects the playground's pages can name in CSS: `effect: lightning`.
pub fn effects() -> sprig::fx::effect::Effects {
    let mut effects = sprig::fx::effect::Effects::new();
    effects.register("lightning", sprig::fx::lightning::Lightning::default());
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
