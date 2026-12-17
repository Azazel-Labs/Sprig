//! Sprig's CSS subset: tokenizer, style sheets, selectors, the cascade and computed styles.
//!
//! The subset is the part of CSS Sprig can compute, lay out and paint without a slow path. Everything outside it is
//! reported with a reason, through the same diagnostics as a typo. [`props::PROPERTIES`] is the list; `sprig spec`
//! prints it.

pub mod animation;
pub mod border_image;
mod calc;
pub mod cascade;
pub mod computed;
pub mod container;
pub mod counters;
mod layers;
pub mod lists;
pub mod media;
pub mod navigation;
mod position;
pub mod property;
pub mod props;
pub mod quotes;
mod recolor;
pub mod selector;
pub mod sheet;
pub mod token;
pub mod transform3d;
pub mod transition;
pub mod values;

pub use cascade::{
    CascadeInput, Feature, RestyleRoot, RuleIndex, StyleChange, Styles, compute, compute_sampled, restyle, restyle_into,
};
pub use computed::ComputedStyle;
pub use recolor::only_colors_differ;
pub use sheet::{Origin, SharedSheet, StyleSheet, parse_inline, parse_sheet, parse_sheet_shared};

use sprig_dom::Status;
use sprig_dom::json;
use sprig_dom::markup::{ATTRIBUTES, ELEMENTS};

/// The defaults every page starts from, before its own sheets.
pub const USER_AGENT_CSS: &str = r#"
head, title, meta, link, style, script, [hidden] { display: none }
[dir="rtl"] { direction: rtl }
[dir="ltr"] { direction: ltr }
:dragging { position: relative; z-index: 2147483647 }
html, body, div, section, header, footer, nav, main, aside, article, form,
address, blockquote, figure, figcaption, dl, dt, dd,
ul, ol, li, p, pre, h1, h2, h3, h4, h5, h6, hr { display: block }
body { margin: 8px }
q::before { content: open-quote }
q::after { content: close-quote }
html, button, input, select, textarea { user-select: none }
p, pre, h1, h2, h3, h4, h5, h6, li, label { user-select: text }
p, pre, ul, ol { margin: 1em 0 }
pre { white-space: pre }
ul, ol { padding-inline-start: 40px; counter-reset: list-item }
li { display: list-item }
ol { list-style-type: decimal }
ul { list-style-type: disc }
:is(ul,ol) ul { list-style-type: circle }
:is(ul,ol) :is(ul,ol) ul { list-style-type: square }
::marker, ::before::marker, ::after::marker { white-space: pre; text-transform: none }
h1 { font-size: 2em; margin: 0.67em 0; font-weight: bold }
h2 { font-size: 1.5em; margin: 0.83em 0; font-weight: bold }
h3 { font-size: 1.17em; margin: 1em 0; font-weight: bold }
h4 { margin: 1.33em 0; font-weight: bold }
h5 { font-size: 0.83em; margin: 1.67em 0; font-weight: bold }
h6 { font-size: 0.67em; margin: 2.33em 0; font-weight: bold }
b, strong { font-weight: bold }
i, em { font-style: italic }
small { font-size: smaller }
sub { vertical-align: sub; font-size: smaller }
sup { vertical-align: super; font-size: smaller }
code, kbd, samp, pre { font-family: monospace }
var, cite, dfn, address { font-style: italic }
mark { background-color: yellow; color: black }
s, del { text-decoration: line-through }
u, ins { text-decoration: underline }
abbr[title] { text-decoration: underline dotted }
blockquote, figure { margin: 1em 40px }
dl { margin: 1em 0 }
dd { margin-inline-start: 40px }
hr { margin: 0.5em 0; border-top: 1px solid #c0c0c0 }
canvas { display: block; width: 300px; height: 150px }
svg, lottie { display: block; overflow: hidden }
img { display: block }
button {
  display: flex; box-sizing: border-box; width: fit-content; align-items: center; justify-content: center;
  padding: 1px 6px; border: 1px solid #767676; border-radius: 3px; background-color: #efefef;
  font-size: 13.333px; cursor: default;
}
button:disabled { color: #6d6d6d; background-color: #f6f6f6; border-color: #c4c4c4 }
a[href] { color: #0000ee; text-decoration: underline }
a:focus-visible, button:focus-visible { outline: 2px solid #2f6fdf; outline-offset: 1px }
input {
  display: block; width: 150px; overflow: hidden; padding: 2px 3px; border: 1px solid #767676; border-radius: 2px;
  background-color: #fff; color: #000; font-size: 13.333px; line-height: 1.2; cursor: text;
}
input:disabled { color: #6d6d6d; background-color: #f6f6f6; border-color: #c4c4c4 }
input:focus { outline: 2px solid #2f6fdf; outline-offset: 0 }
textarea {
  display: block; width: 180px; height: 2.4em; overflow-x: hidden; overflow-y: auto; padding: 2px 3px;
  border: 1px solid #767676; border-radius: 2px; background-color: #fff; color: #000; font-size: 13.333px;
  line-height: 1.2; cursor: text;
}
textarea:disabled { color: #6d6d6d; background-color: #f6f6f6; border-color: #c4c4c4 }
textarea:focus { outline: 2px solid #2f6fdf; outline-offset: 0 }
textarea:placeholder-shown sprig-text { color: #757575 }
textarea > sprig-text { white-space: pre-wrap; overflow-wrap: break-word }
textarea sprig-caret, textarea sprig-selection { bottom: auto; height: 1.2em }
sprig-default { display: none }
input:placeholder-shown sprig-text { color: #757575 }
input[type="checkbox"], input[type="radio"] {
  display: flex; align-items: center; justify-content: center; box-sizing: border-box; width: 13px; height: 13px;
  margin: 3px 3px 3px 4px; padding: 0; cursor: default; overflow: visible;
}
input[type="radio"] { border-radius: 50% }
input[type="checkbox"]:checked, input[type="radio"]:checked { background-color: #2f6fdf; border-color: #2f6fdf }
input[type="checkbox"]:disabled:checked, input[type="radio"]:disabled:checked {
  background-color: #a0a0a0; border-color: #a0a0a0;
}
sprig-check { display: block; flex: none; visibility: hidden; pointer-events: none }
input:checked > sprig-check { visibility: visible }
input[type="checkbox"] > sprig-check {
  width: 28%; height: 60%; margin-top: -15%; border: solid #fff; border-width: 0 2px 2px 0; transform: rotate(45deg);
}
input[type="radio"] > sprig-check { width: 42%; height: 42%; border-radius: 50%; background-color: #fff }
input[type="range"] {
  display: flex; align-items: center; box-sizing: border-box; width: 129px; height: 16px; margin: 2px;
  padding: 0 7px; border: none; background-color: transparent; cursor: default; overflow: visible;
}
sprig-track {
  display: flex; align-items: center; flex: 1; height: 4px; border-radius: 2px; background-color: #c4c4c4;
  pointer-events: none;
}
sprig-fill { display: block; flex: none; width: 50%; height: 100%; border-radius: 2px; background-color: #2f6fdf }
sprig-thumb {
  display: block; flex: none; box-sizing: border-box; width: 14px; height: 14px; margin: 0 -7px; border-radius: 50%;
  border: 2px solid #fff; background-color: #2f6fdf; box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.3);
}
input[type="range"]:disabled sprig-fill, input[type="range"]:disabled sprig-thumb { background-color: #a0a0a0 }
input[type="checkbox"]:focus, input[type="radio"]:focus, input[type="range"]:focus { outline: none }
input[type="checkbox"]:focus-visible, input[type="radio"]:focus-visible, input[type="range"]:focus-visible {
  outline: 2px solid #2f6fdf; outline-offset: 1px;
}
select {
  display: flex; box-sizing: border-box; width: fit-content; min-width: 4em; align-items: center;
  padding: 1px 6px; border: 1px solid #767676; border-radius: 3px; background-color: #fff; color: #000;
  font-size: 13.333px; line-height: 1.2; cursor: default;
}
select:disabled { color: #6d6d6d; background-color: #f6f6f6; border-color: #c4c4c4 }
select:focus { outline: none }
select:focus-visible { outline: 2px solid #2f6fdf; outline-offset: 0 }
select > option, select > optgroup { display: none }
sprig-shown { display: block; flex: 1; overflow: hidden; white-space: pre; min-height: 1.2em; pointer-events: none }
sprig-arrow {
  display: block; flex: none; box-sizing: border-box; width: 6px; height: 6px; margin: -3px 1px 0 8px;
  border: solid; border-width: 0 1.5px 1.5px 0; transform: rotate(45deg); pointer-events: none;
}
sprig-picker {
  display: block; position: fixed; left: 0; top: 0; z-index: 2147483647; box-sizing: border-box; max-height: 300px;
  overflow-y: auto; padding: 2px 0; border: 1px solid #767676; border-radius: 3px; background-color: #fff;
  color: #000; box-shadow: 0 2px 8px rgba(0, 0, 0, 0.25); white-space: pre;
}
sprig-option, sprig-group { display: block; padding: 1px 6px; min-height: 1.2em }
sprig-group { font-weight: bold }
sprig-option.grouped { padding-left: 18px }
sprig-option:hover { background-color: #dbe6fb }
sprig-picker > sprig-option.active { background-color: #2f6fdf; color: #fff }
sprig-option[disabled] { color: #a0a0a0; background-color: transparent }
sprig-list {
  display: block; flex: 1; align-self: stretch; margin: -1px -6px; padding: 1px 0; overflow-y: auto; white-space: pre;
}
sprig-list > sprig-option:checked { background-color: #2f6fdf; color: #fff }
sprig-list > sprig-option { padding-right: 16px }
select:focus-visible sprig-list > sprig-option.active { outline: 1px dotted currentColor; outline-offset: -1px }
sprig-text { display: block; position: relative; white-space: pre; min-height: 1.2em }
sprig-caret, sprig-selection, sprig-preedit {
  position: absolute; left: 0; top: 0; bottom: 0; visibility: hidden; pointer-events: none;
}
sprig-preedit { top: auto; width: 0; height: 1px; background-color: currentColor }
sprig-preedit.on { visibility: visible }
sprig-caret { width: 1px; background-color: currentColor }
sprig-selection { width: 0; background-color: rgba(47, 111, 223, 0.35) }
sprig-caret.on, sprig-selection.on { visibility: visible }
sprig-caret.on { animation: sprig-caret-blink 1s step-end infinite }
@keyframes sprig-caret-blink { 50% { background-color: transparent } }
sprig-caret[data-user="2"] { background-color: #d93a3a } sprig-selection[data-user="2"] { background-color: rgba(217, 58, 58, 0.35) }
sprig-caret[data-user="3"] { background-color: #2e9e4f } sprig-selection[data-user="3"] { background-color: rgba(46, 158, 79, 0.35) }
sprig-caret[data-user="4"] { background-color: #d9a400 } sprig-selection[data-user="4"] { background-color: rgba(217, 164, 0, 0.35) }
sprig-caret[data-user="5"] { background-color: #9b4dd6 } sprig-selection[data-user="5"] { background-color: rgba(155, 77, 214, 0.35) }
sprig-caret[data-user="6"] { background-color: #e06a1b } sprig-selection[data-user="6"] { background-color: rgba(224, 106, 27, 0.35) }
sprig-caret[data-user="7"] { background-color: #1aa3b3 } sprig-selection[data-user="7"] { background-color: rgba(26, 163, 179, 0.35) }
sprig-caret[data-user="8"] { background-color: #d6458f } sprig-selection[data-user="8"] { background-color: rgba(214, 69, 143, 0.35) }
sprig-keyboard {
  display: flex; flex-direction: column; gap: 4px; position: absolute; left: 0; top: 0; padding: 6px;
  border-radius: 6px; background-color: #26282c; color: #fff; font-size: 14px; line-height: 1.2; visibility: hidden;
}
sprig-keyboard.open { visibility: visible }
sprig-keyrow { display: flex; gap: 4px; justify-content: center }
sprig-key {
  display: flex; align-items: center; justify-content: center; min-width: 30px; height: 32px; padding: 0 6px;
  border-radius: 4px; background-color: #44474d; cursor: default;
}
sprig-key[data-key="space"] { width: 150px }
sprig-keyboard[data-mode="email"] sprig-key[data-key="space"] { width: 80px }
sprig-keyboard[data-mode="numeric"] sprig-key, sprig-keyboard[data-mode="decimal"] sprig-key,
sprig-keyboard[data-mode="number"] sprig-key, sprig-keyboard[data-mode="tel"] sprig-key { width: 44px }
sprig-key.on { background-color: #5b6270 }
sprig-key.locked { background-color: #7a8396 }
sprig-key:focus { background-color: #2f6fdf }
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
    out += "\n  ],\n  \"selectors\": {\n    \"simple\": [\"type\", \"*\", \".class\", \"#id\", \"[attr]\", \"[attr=value]\", \"[attr~=value]\", \"[attr|=value]\", \"[attr^=value]\", \"[attr$=value]\", \"[attr*=value]\", \"[attr=value i]\", \"[attr=value s]\"],\n    \"combinators\": [\"descendant (space)\", \"child (>)\", \"next sibling (+)\", \"subsequent sibling (~)\"],\n    \"pseudo_classes\": [";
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
            json::string(&if p.status == Status::Supported {
                format!("{} | inherit | initial | unset | revert", p.syntax)
            } else {
                p.syntax.to_owned()
            }),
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
    out += "  \"colors\": [\"#rgb\", \"#rgba\", \"#rrggbb\", \"#rrggbbaa\", \"rgb()\", \"rgba()\", \"hsl()\", \"hsla()\", \"hwb()\", \"lab()\", \"lch()\", \"oklab()\", \"oklch()\", \"color()\", \"color-mix()\", \"relative colors (rgb(from c r g b))\", \"named colors\", \"transparent\", \"currentColor\"],\n";
    out += "  \"custom_properties\": \"--name: value; read with var(--name, fallback)\",\n";
    out += &format!(
        "  \"registered_properties\": {},\n",
        json::string(&format!(
            "@property --name {{ syntax: '<length>'; inherits: false; initial-value: 0px }}: {}; registered values are computed and transition and animate",
            property::SUPPORTED
        ))
    );
    out += "  \"at_rules\": [\"@media\", \"@supports\", \"@layer\", \"@container\", \"@keyframes\", \"@counter-style\", \"@property\"]\n}\n";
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
        assert!(j.contains("[attr=value i]"));
        assert!(j.contains("[attr=value s]"));
        assert!(j.contains("\"name\":\"grid-template-columns\""));
        assert!(j.contains("\"status\":\"planned M"));
        assert!(j.contains("\":hover\""));
        assert!(j.contains("{\"name\":\"table-layout\",\"instead\":\"tables aren't supported; use display: grid\"}"));
    }
}
