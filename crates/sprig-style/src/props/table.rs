//! The property table: every property Sprig knows, its syntax and milestone, and the ones it never will.

use super::*;

/// A property Sprig knows.
pub struct PropSpec {
    pub name: &'static str,
    pub group: &'static str,
    /// Property-specific values, in CSS value-definition style. Every supported property also accepts
    /// `inherit`, `initial`, `unset` and `revert` (Sprig's alias for `unset`).
    pub syntax: &'static str,
    pub inherited: bool,
    pub status: Status,
}

const fn p(name: &'static str, group: &'static str, syntax: &'static str) -> PropSpec {
    PropSpec {
        name,
        group,
        syntax,
        inherited: false,
        status: Status::Supported,
    }
}

const fn inh(name: &'static str, group: &'static str, syntax: &'static str) -> PropSpec {
    PropSpec {
        inherited: true,
        ..p(name, group, syntax)
    }
}

const fn later(name: &'static str, group: &'static str, syntax: &'static str, milestone: &'static str) -> PropSpec {
    PropSpec {
        status: Status::Planned(milestone),
        ..p(name, group, syntax)
    }
}

pub(crate) const LEN: &str = "<length> | <percentage>";
pub(crate) const LEN_AUTO: &str = "<length> | <percentage> | auto";
pub(crate) const SIZE: &str = "<length> | <percentage> | auto | min-content | max-content | fit-content | stretch";
pub(crate) const MAX_SIZE: &str = "<length> | <percentage> | none | min-content | max-content | fit-content | stretch";
pub(crate) const CONTENT: &str = "[safe | unsafe]? <start | end | flex-start | flex-end | center | left | right> | stretch | \
     space-between | space-around | space-evenly | normal";
pub(crate) const ITEMS: &str = "[safe | unsafe]? <start | end | self-start | self-end | flex-start | flex-end | center | left | \
     right> | baseline | stretch | normal";

pub(crate) const BORDER_STYLE: &str = "none | solid | dashed | dotted | double | groove | ridge | inset | outset";
pub(crate) const AUTO_TRACKS: &str = "<track-size>+ where <track-size> = <length> | <percentage> | <flex> | auto | min-content | max-content | minmax(<min>, <max>) | fit-content(<length>)";
pub(crate) const TRACKS: &str = "none | [<line-names>? <track>]+ <line-names>? where <track> = <length> | <percentage> | <flex> | auto | min-content | max-content | minmax(<min>, <max>) | fit-content(<length>) | repeat(<count> | auto-fill | auto-fit, [<line-names>? <track>]+ <line-names>?), and <line-names> = [<custom-ident>*]";
pub(crate) const LINE: &str = "auto | <integer> <custom-ident>? | <custom-ident> | span [<integer> || <custom-ident>]";

/// Every property Sprig knows, supported or planned.
pub const PROPERTIES: &[PropSpec] = &[
    // Box.
    p("display", "box", "none | block | flow-root | flex | grid | inline"),
    p("position", "box", "static | relative | absolute | fixed"),
    p("z-index", "box", "auto | <integer>"),
    p("inset", "box", "<length-auto>{1,4}"),
    p("top", "box", LEN_AUTO),
    p("right", "box", LEN_AUTO),
    p("bottom", "box", LEN_AUTO),
    p("left", "box", LEN_AUTO),
    p("width", "box", SIZE),
    p("height", "box", SIZE),
    p("min-width", "box", SIZE),
    p("min-height", "box", SIZE),
    p("max-width", "box", MAX_SIZE),
    p("max-height", "box", MAX_SIZE),
    p("aspect-ratio", "box", "auto | <number> | <number> / <number>"),
    p("box-sizing", "box", "content-box | border-box"),
    p("float", "box", "none | left | right"),
    p("clear", "box", "none | left | right | both"),
    p("contain", "box", "none | content | [layout || paint || style]"),
    p("overflow", "box", "[visible | hidden | clip | scroll | auto]{1,2}"),
    p("overflow-x", "box", "visible | hidden | clip | scroll | auto"),
    p("overflow-y", "box", "visible | hidden | clip | scroll | auto"),
    p("scrollbar-width", "box", "auto | thin | none"),
    inh("scrollbar-color", "box", "auto | <color> <color>"),
    // Spacing.
    p("margin", "spacing", "<length-auto>{1,4}"),
    p("margin-top", "spacing", LEN_AUTO),
    p("margin-right", "spacing", LEN_AUTO),
    p("margin-bottom", "spacing", LEN_AUTO),
    p("margin-left", "spacing", LEN_AUTO),
    p("padding", "spacing", "<length>{1,4}"),
    p("padding-top", "spacing", LEN),
    p("padding-right", "spacing", LEN),
    p("padding-bottom", "spacing", LEN),
    p("padding-left", "spacing", LEN),
    p("gap", "spacing", "<row-gap> <column-gap>?"),
    p("row-gap", "spacing", LEN),
    p("column-gap", "spacing", LEN),
    // Flex.
    p(
        "flex",
        "flex",
        "none | auto | initial | <grow> <shrink>? <basis>? | <basis>",
    ),
    p("flex-direction", "flex", "row | row-reverse | column | column-reverse"),
    p("flex-wrap", "flex", "nowrap | [wrap | wrap-reverse] || balance"),
    p("flex-flow", "flex", "<flex-direction> || <flex-wrap>"),
    p("flex-line-count", "flex", "<integer [1,inf]>"),
    p("flex-grow", "flex", "<number>"),
    p("flex-shrink", "flex", "<number>"),
    p(
        "flex-basis",
        "flex",
        "content | <length> | <percentage> | auto | min-content | max-content | fit-content | stretch",
    ),
    p("justify-content", "flex", CONTENT),
    p("align-content", "flex", CONTENT),
    p("align-items", "flex", ITEMS),
    p(
        "align-self",
        "flex",
        "auto | [safe | unsafe]? <start | end | self-start | self-end | flex-start | flex-end | center> | baseline | \
         stretch",
    ),
    p("place-content", "flex", "<align-content> <justify-content>?"),
    p("place-items", "flex", "<align-items> <justify-items>?"),
    p("place-self", "flex", "<align-self> <justify-self>?"),
    // Grid.
    p("grid-template-columns", "grid", TRACKS),
    p("grid-template-rows", "grid", TRACKS),
    p("grid-auto-columns", "grid", AUTO_TRACKS),
    p("grid-auto-rows", "grid", AUTO_TRACKS),
    p(
        "grid-template-areas",
        "grid",
        "none | <string>+, each a row of cells: an area's name or . for none",
    ),
    p(
        "grid-template",
        "grid",
        "none | <rows> / <columns> | [<line-names>? <string> <track-size>? <line-names>?]+ [/ <columns>]?",
    ),
    p("grid-area", "grid", "<line> [/ <line>]{0,3}"),
    p("grid-column", "grid", "<line> [/ <line>]?"),
    p("grid-row", "grid", "<line> [/ <line>]?"),
    p("grid-column-start", "grid", LINE),
    p("grid-column-end", "grid", LINE),
    p("grid-row-start", "grid", LINE),
    p("grid-row-end", "grid", LINE),
    p("grid-auto-flow", "grid", "row | column | row dense | column dense"),
    p("justify-items", "grid", ITEMS),
    p(
        "justify-self",
        "grid",
        "auto | [safe | unsafe]? <start | end | self-start | self-end | center | left | right> | baseline | stretch",
    ),
    // Paint.
    p(
        "background",
        "paint",
        "[<gradient> || <position> [/ <size>]? || <repeat>]#, the last with a <color> or only one | none",
    ),
    p("background-color", "paint", "<color>"),
    p("background-image", "paint", "[<gradient> | url()]# | none"),
    p(
        "background-position",
        "paint",
        "[[left | center | right | <length>] [top | center | bottom | <length>]?]#",
    ),
    p(
        "background-size",
        "paint",
        "[[<length> | auto]{1,2} | cover | contain]#",
    ),
    p(
        "background-repeat",
        "paint",
        "[repeat-x | repeat-y | [repeat | no-repeat | round]{1,2}]#",
    ),
    p("border", "paint", "<length> || <border-style> || <color>"),
    p("outline", "paint", "<length> || <outline-style> || <color>"),
    p("outline-width", "paint", "<length>"),
    p(
        "outline-style",
        "paint",
        "none | solid | dashed | dotted | double | groove | ridge | inset | outset | auto",
    ),
    p("outline-color", "paint", "<color> | auto"),
    p("outline-offset", "paint", "<length>"),
    p("border-top", "paint", "<length> || <border-style> || <color>"),
    p("border-right", "paint", "<length> || <border-style> || <color>"),
    p("border-bottom", "paint", "<length> || <border-style> || <color>"),
    p("border-left", "paint", "<length> || <border-style> || <color>"),
    p("border-width", "paint", "<length>{1,4}"),
    p(
        "border-style",
        "paint",
        "[none | solid | dashed | dotted | double | groove | ridge | inset | outset]{1,4}",
    ),
    p("border-color", "paint", "<color>{1,4}"),
    p("border-top-width", "paint", "<length>"),
    p("border-right-width", "paint", "<length>"),
    p("border-bottom-width", "paint", "<length>"),
    p("border-left-width", "paint", "<length>"),
    p("border-top-style", "paint", BORDER_STYLE),
    p("border-right-style", "paint", BORDER_STYLE),
    p("border-bottom-style", "paint", BORDER_STYLE),
    p("border-left-style", "paint", BORDER_STYLE),
    p("border-top-color", "paint", "<color>"),
    p("border-right-color", "paint", "<color>"),
    p("border-bottom-color", "paint", "<color>"),
    p("border-left-color", "paint", "<color>"),
    p("border-radius", "paint", "<length>{1,4}"),
    p("border-top-left-radius", "paint", LEN),
    p("border-top-right-radius", "paint", LEN),
    p("border-bottom-right-radius", "paint", LEN),
    p("border-bottom-left-radius", "paint", LEN),
    p(
        "box-shadow",
        "paint",
        "none | [inset? <x> <y> <blur>? <spread>? <color>?]#",
    ),
    p("opacity", "paint", "<number> | <percentage>"),
    p("isolation", "paint", "auto | isolate"),
    p("filter", "paint", "none | <filter-function>+"),
    p("backdrop-filter", "paint", "none | <filter-function>+"),
    p("effect", "paint", "none | <custom-ident>#"),
    p(
        "transform",
        "paint",
        "none | [translate() | translateX() | translateY() | scale() | scaleX() | scaleY() | rotate() | skew() | skewX() | skewY() | matrix()]+",
    ),
    p(
        "transform-origin",
        "paint",
        "[left | center | right | <length>] [top | center | bottom | <length>]?",
    ),
    p(
        "clip-path",
        "paint",
        "none | url(#id) | inset() | circle() | ellipse() | polygon() | path()",
    ),
    p("mask", "paint", "none | url(#id) | <gradient>"),
    p("mask-image", "paint", "none | url(#id) | <gradient>"),
    p("mask-type", "paint", "luminance | alpha"),
    // Text.
    inh("color", "text", "<color>"),
    inh(
        "font-family",
        "text",
        "[<family-name> | sans-serif | serif | monospace | system-ui]#",
    ),
    inh(
        "font-size",
        "text",
        "<length> | <percentage> | xx-small | x-small | small | medium | large | x-large | xx-large | smaller | larger",
    ),
    inh(
        "font-weight",
        "text",
        "normal | bold | bolder | lighter | <number 1-1000>",
    ),
    inh("font-style", "text", "normal | italic | oblique"),
    inh(
        "font",
        "text",
        "[<font-style> || <font-weight> || normal]? <font-size>[/<line-height>]? <font-family>",
    ),
    inh("line-height", "text", "normal | <number> | <length> | <percentage>"),
    inh(
        "text-align",
        "text",
        "start | end | left | right | center | -webkit-left | -webkit-right | -webkit-center",
    ),
    inh("direction", "text", "ltr | rtl"),
    inh("white-space", "text", "normal | nowrap | pre | pre-wrap"),
    inh("overflow-wrap", "text", "normal | break-word | anywhere"),
    inh("word-wrap", "text", "normal | break-word | anywhere"),
    inh("word-break", "text", "normal | keep-all | break-all | break-word"),
    inh("text-shadow", "text", "none | [<color>? <x> <y> <blur>?]#"),
    p("text-overflow", "text", "clip | ellipsis"),
    inh("letter-spacing", "text", "normal | <length>"),
    p(
        "vertical-align",
        "text",
        "baseline | sub | super | text-top | text-bottom | middle | top | bottom | <length> | <percentage>",
    ),
    inh("text-transform", "text", "none | uppercase | lowercase | capitalize"),
    p("content", "text", "normal | none | [<string> | attr(<name>)]+"),
    p(
        "text-decoration",
        "text",
        "<text-decoration-line> || <text-decoration-style> || <color>",
    ),
    p(
        "text-decoration-line",
        "text",
        "none | [underline || overline || line-through]",
    ),
    p("text-decoration-color", "text", "<color>"),
    p(
        "text-decoration-style",
        "text",
        "solid | double | dotted | dashed | wavy",
    ),
    // Images.
    p("object-fit", "paint", "fill | contain | cover | none | scale-down"),
    p("object-position", "paint", "<position>"),
    inh(
        "image-rendering",
        "paint",
        "auto | smooth | high-quality | pixelated | crisp-edges",
    ),
    p("image-tint", "paint", "none | <color>"),
    p(
        "border-image",
        "paint",
        "<'border-image-source'> || <'border-image-slice'> [/ <'border-image-width'> | / <'border-image-width'>? / <'border-image-outset'>]? || <'border-image-repeat'>",
    ),
    p("border-image-source", "paint", "none | <url> | <gradient>"),
    p("border-image-slice", "paint", "[<number> | <percentage>]{1,4} && fill?"),
    p(
        "border-image-width",
        "paint",
        "[<length> | <percentage> | <number> | auto]{1,4}",
    ),
    p("border-image-outset", "paint", "[<length> | <number>]{1,4}"),
    p(
        "border-image-repeat",
        "paint",
        "[stretch | repeat | round | space]{1,2}",
    ),
    // Interaction.
    inh("visibility", "interaction", "visible | hidden"),
    inh(
        "cursor",
        "interaction",
        "auto | default | pointer | text | move | grab | not-allowed | ...",
    ),
    inh("pointer-events", "interaction", "auto | none"),
    inh("user-select", "interaction", "auto | none | text"),
    p(
        "touch-action",
        "interaction",
        "auto | none | [pan-x || pan-y || pinch-zoom] | manipulation",
    ),
    // Svg: also presentation attributes of svg elements.
    inh("fill", "svg", "none | <color> | url(#id) [none | <color>]?"),
    inh("fill-rule", "svg", "nonzero | evenodd"),
    inh("clip-rule", "svg", "nonzero | evenodd"),
    inh("fill-opacity", "svg", "<number> | <percentage>"),
    inh("stroke", "svg", "none | <color>"),
    inh("stroke-width", "svg", "<number> | <length> | <percentage>"),
    inh("stroke-linecap", "svg", "butt | round | square"),
    inh("stroke-linejoin", "svg", "miter | round | bevel"),
    inh("stroke-miterlimit", "svg", "<number>"),
    inh("stop-color", "svg", "<color>"),
    inh("stop-opacity", "svg", "<number> | <percentage>"),
    inh(
        "stroke-dasharray",
        "svg",
        "none | [<length> | <percentage> | <number>]#",
    ),
    inh("stroke-dashoffset", "svg", "<length> | <percentage> | <number>"),
    inh("stroke-opacity", "svg", "<number> | <percentage>"),
    inh("text-anchor", "svg", "start | middle | end"),
    inh(
        "dominant-baseline",
        "svg",
        "auto | alphabetic | middle | central | hanging | text-top | text-bottom | ...",
    ),
    p(
        "transition",
        "motion",
        "none | [<property>? || <duration> || <easing> || <delay>]#",
    ),
    p("transition-property", "motion", "none | [all | <property>]#"),
    p("transition-duration", "motion", "<time>#"),
    p("transition-delay", "motion", "<time>#"),
    p(
        "transition-timing-function",
        "motion",
        "[linear | ease | ease-in | ease-out | ease-in-out | step-start | step-end | cubic-bezier() | steps()]#",
    ),
    p("transition-behavior", "motion", "[normal | allow-discrete]#"),
    p(
        "animation",
        "motion",
        "[<name> || <duration> || <easing> || <delay> || <count> || <direction> || <fill-mode> || <play-state>]#",
    ),
    p("animation-name", "motion", "[none | <name>]#"),
    p("animation-duration", "motion", "[auto | <time>]#"),
    p(
        "animation-timing-function",
        "motion",
        "[linear | ease | ease-in | ease-out | ease-in-out | step-start | step-end | cubic-bezier() | steps()]#",
    ),
    p("animation-delay", "motion", "<time>#"),
    p("animation-iteration-count", "motion", "[infinite | <number>]#"),
    p(
        "animation-direction",
        "motion",
        "[normal | reverse | alternate | alternate-reverse]#",
    ),
    p("animation-fill-mode", "motion", "[none | forwards | backwards | both]#"),
    p("animation-play-state", "motion", "[running | paused]#"),
    // Planned.
    later("perspective", "paint", "none | <length>", "M6"),
    later("perspective-origin", "paint", "<position>", "M6"),
    later("transform-style", "paint", "flat | preserve-3d", "M6"),
    later("backface-visibility", "paint", "visible | hidden", "M6"),
];

/// Properties Sprig deliberately leaves out, and what to use instead.
pub const UNSUPPORTED: &[(&str, &str)] = &[
    (
        "list-style",
        "list markers aren't drawn; use a real element for the marker",
    ),
    ("table-layout", "tables aren't supported; use display: grid"),
];

pub fn spec(name: &str) -> Option<&'static PropSpec> {
    PROPERTIES.iter().find(|p| p.name == name)
}

/// Checks a property name: its spec, or why it can't be used.
pub fn lookup(name: &str) -> Result<&'static PropSpec, DeclError> {
    if let Some(s) = spec(name) {
        return match s.status {
            Status::Supported => Ok(s),
            Status::Planned(m) => Err(DeclError::Planned { milestone: m }),
        };
    }
    if let Some((_, reason)) = UNSUPPORTED
        .iter()
        .find(|(n, _)| *n == name || name.starts_with(&format!("{n}-")))
    {
        return Err(DeclError::Unsupported { reason });
    }
    if name.starts_with('-') {
        return Err(DeclError::Unsupported {
            reason: "vendor-prefixed properties aren't needed; use the unprefixed name",
        });
    }
    if name.starts_with("animation") || name.starts_with("transform-") {
        return Err(DeclError::Planned { milestone: "M3" });
    }
    if name.starts_with("background-") {
        return Err(DeclError::Planned { milestone: "M1" });
    }
    Err(DeclError::Unknown {
        suggestion: sprig_dom::diag::suggest(name, PROPERTIES.iter().map(|p| p.name)),
    })
}
