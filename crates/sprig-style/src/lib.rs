//! Sprig's CSS subset: tokenizer, style sheets, selectors, the cascade and computed styles.
//!
//! The subset is the part of CSS Sprig can compute, lay out and paint without a slow path. Everything outside it is
//! reported with a reason, through the same diagnostics as a typo. [`props::PROPERTIES`] is the list; `sprig spec`
//! prints it.

mod calc;
pub mod cascade;
pub mod computed;
pub mod props;
pub mod selector;
pub mod sheet;
pub mod token;
pub mod transition;
pub mod values;

pub use cascade::{CascadeInput, Feature, RestyleRoot, RuleIndex, StyleChange, Styles, compute, restyle, restyle_into};
pub use computed::ComputedStyle;
pub use sheet::{Origin, StyleSheet, parse_inline, parse_sheet};

use sprig_dom::Status;
use sprig_dom::json;
use sprig_dom::markup::{ATTRIBUTES, ELEMENTS};

/// The defaults every page starts from, before its own sheets.
pub const USER_AGENT_CSS: &str = r#"
head, title, meta, link, style, script, [hidden] { display: none }
html, body, div, section, header, footer, nav, main, aside, article, form,
ul, ol, li, p, h1, h2, h3, h4, h5, h6, hr { display: block }
body { margin: 8px }
p, ul, ol { margin: 1em 0 }
ul, ol { padding-left: 40px }
h1 { font-size: 2em; margin: 0.67em 0; font-weight: bold }
h2 { font-size: 1.5em; margin: 0.83em 0; font-weight: bold }
h3 { font-size: 1.17em; margin: 1em 0; font-weight: bold }
h4 { margin: 1.33em 0; font-weight: bold }
h5 { font-size: 0.83em; margin: 1.67em 0; font-weight: bold }
h6 { font-size: 0.67em; margin: 2.33em 0; font-weight: bold }
b, strong { font-weight: bold }
i, em { font-style: italic }
small { font-size: smaller }
code { font-family: monospace }
hr { margin: 0.5em 0; border-top: 1px solid #c0c0c0 }
canvas { display: block; width: 300px; height: 150px }
svg, lottie { display: block; overflow: hidden }
button {
  display: flex; width: fit-content; align-items: center; justify-content: center;
  padding: 1px 6px; border: 1px solid #767676; border-radius: 3px; background-color: #efefef;
  font-size: 13.333px; cursor: default;
}
button:disabled { color: #6d6d6d; background-color: #f6f6f6; border-color: #c4c4c4 }
a:focus-visible, button:focus-visible { outline: 2px solid #2f6fdf; outline-offset: 1px }
"#;

fn status_json(s: Status) -> String {
    match s {
        Status::Supported => "\"supported\"".into(),
        Status::Planned(m) => format!("\"planned {m}\""),
    }
}

/// The supported subset as JSON: elements, attributes, selectors, properties and values, each with its status.
pub fn spec_json() -> String {
    let mut out = String::from("{\n  \"elements\": [");
    for (i, e) in ELEMENTS.iter().enumerate() {
        out += if i == 0 { "\n" } else { ",\n" };
        out += &format!(
            "    {{\"name\":{},\"meaning\":{},\"status\":{}}}",
            json::string(e.name),
            json::string(e.meaning),
            status_json(e.status)
        );
    }
    out += "\n  ],\n  \"attributes\": [";
    for (i, (n, m)) in ATTRIBUTES.iter().enumerate() {
        out += if i == 0 { "\n" } else { ",\n" };
        out += &format!("    {{\"name\":{},\"meaning\":{}}}", json::string(n), json::string(m));
    }
    out += ",\n    {\"name\":\"data-*\",\"meaning\":\"Your own data, for scripts and attribute selectors\"}";
    out += ",\n    {\"name\":\"on*\",\"meaning\":\"Names a script handler for an event (M2)\"}";
    out += "\n  ],\n  \"selectors\": {\n    \"simple\": [\"type\", \"*\", \".class\", \"#id\", \"[attr]\", \"[attr=value]\", \"[attr~=value]\", \"[attr|=value]\", \"[attr^=value]\", \"[attr$=value]\", \"[attr*=value]\"],\n    \"combinators\": [\"descendant (space)\", \"child (>)\"],\n    \"pseudo_classes\": [";
    for (i, p) in selector::pseudo_classes().enumerate() {
        if i > 0 {
            out += ", ";
        }
        out += &json::string(&format!(":{p}"));
    }
    out += "]\n  },\n  \"properties\": [";
    for (i, p) in props::PROPERTIES.iter().enumerate() {
        out += if i == 0 { "\n" } else { ",\n" };
        out += &format!(
            "    {{\"name\":{},\"group\":{},\"values\":{},\"inherited\":{},\"status\":{}}}",
            json::string(p.name),
            json::string(p.group),
            json::string(p.syntax),
            p.inherited,
            status_json(p.status)
        );
    }
    out += "\n  ],\n  \"left_out\": [";
    for (i, (name, instead)) in props::UNSUPPORTED.iter().enumerate() {
        out += if i == 0 { "\n" } else { ",\n" };
        out += &format!(
            "    {{\"name\":{},\"instead\":{}}}",
            json::string(name),
            json::string(instead)
        );
    }
    out += "\n  ],\n  \"units\": [\"px\", \"%\", \"em\", \"rem\", \"vw\", \"vh\", \"pt\", \"fr (grid tracks)\", \"deg\", \"rad\", \"turn\"],\n";
    out += "  \"colors\": [\"#rgb\", \"#rgba\", \"#rrggbb\", \"#rrggbbaa\", \"rgb()\", \"rgba()\", \"hsl()\", \"hsla()\", \"named colors\", \"transparent\", \"currentColor\"],\n";
    out += "  \"custom_properties\": \"--name: value; read with var(--name, fallback)\"\n}\n";
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sprig_dom::{Atoms, SourceId};

    #[test]
    fn user_agent_sheet_is_clean() {
        let mut atoms = Atoms::default();
        let mut diags = Vec::new();
        let s = parse_sheet(
            USER_AGENT_CSS,
            SourceId(0),
            0,
            Origin::UserAgent,
            &mut atoms,
            &mut diags,
        );
        assert!(diags.is_empty(), "{diags:?}");
        assert!(s.rules.len() > 10);
    }

    #[test]
    fn spec_lists_everything() {
        let j = spec_json();
        assert!(j.contains("\"name\":\"grid-template-columns\""));
        assert!(j.contains("\"status\":\"planned M3\""));
        assert!(j.contains("\":hover\""));
        assert!(j.contains("{\"name\":\"table-layout\",\"instead\":\"tables aren't supported; use display: grid\"}"));
    }
}
