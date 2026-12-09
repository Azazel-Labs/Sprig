//! Properties: the table of what Sprig supports, the declaration parser, and how declarations apply to a computed
//! style.

use std::sync::Arc;

use sprig_dom::Status;

use crate::animation::{Animations, Direction, Fill};
use crate::computed::*;
use crate::token::{Tok, Token, lowercase};
use crate::transition::{Animatable, Easing, StepPosition, TransitionProperty, Transitions};
use crate::values::*;

/// A property Sprig knows.
pub struct PropSpec {
    pub name: &'static str,
    pub group: &'static str,
    /// The accepted values, in CSS value-definition style.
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

const LEN: &str = "<length> | <percentage>";
const LEN_AUTO: &str = "<length> | <percentage> | auto";
const SIZE: &str = "<length> | <percentage> | auto | min-content | max-content | fit-content | stretch";
const MAX_SIZE: &str = "<length> | <percentage> | none | min-content | max-content | fit-content | stretch";
const CONTENT: &str = "[safe | unsafe]? <start | end | flex-start | flex-end | center | left | right> | stretch | \
     space-between | space-around | space-evenly | normal";
const ITEMS: &str = "[safe | unsafe]? <start | end | self-start | self-end | flex-start | flex-end | center | left | \
     right> | baseline | stretch | normal";

const BORDER_STYLE: &str = "none | solid | dashed | dotted | double | groove | ridge | inset | outset";
const AUTO_TRACKS: &str = "<track-size>+ where <track-size> = <length> | <percentage> | <flex> | auto | min-content | max-content | minmax(<min>, <max>) | fit-content(<length>)";
const TRACKS: &str = "none | [<line-names>? <track>]+ <line-names>? where <track> = <length> | <percentage> | <flex> | auto | min-content | max-content | minmax(<min>, <max>) | fit-content(<length>) | repeat(<count> | auto-fill | auto-fit, [<line-names>? <track>]+ <line-names>?), and <line-names> = [<custom-ident>*]";
const LINE: &str = "auto | <integer> <custom-ident>? | <custom-ident> | span [<integer> || <custom-ident>]";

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
    inh("text-shadow", "text", "none | [<color>? <x> <y> <blur>?]#"),
    p("text-overflow", "text", "clip | ellipsis"),
    inh("letter-spacing", "text", "normal | <length>"),
    inh("text-transform", "text", "none | uppercase | lowercase | capitalize"),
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
    later(
        "vertical-align",
        "text",
        "baseline | top | middle | bottom | text-top | text-bottom | sub | super | <length> | <percentage>",
        "M6",
    ),
    later("content", "text", "normal | none | <string>+", "M6"),
    later("filter", "paint", "none | <filter-function>+", "M6"),
    later("backdrop-filter", "paint", "none | <filter-function>+", "M6"),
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

/// Why a declaration wasn't used.
#[derive(Clone, Debug, PartialEq)]
pub enum DeclError {
    Unknown {
        suggestion: Option<&'static str>,
    },
    Unsupported {
        reason: &'static str,
    },
    Planned {
        milestone: &'static str,
    },
    /// The value didn't parse; the property's syntax says what would.
    Invalid {
        syntax: &'static str,
    },
    /// A value Sprig understands but leaves out, with a reason.
    UnsupportedValue {
        reason: &'static str,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontSizeValue {
    Length(Length),
    Px(f32),
    Smaller,
    Larger,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontWeightValue {
    Absolute(u16),
    Bolder,
    Lighter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineHeightValue {
    Normal,
    Number(f32),
    Length(Length),
}

/// One longhand declaration, parsed.
#[derive(Clone, Debug, PartialEq)]
pub enum Decl {
    Display(Display),
    Position(Position),
    /// `z-index`: `None` is `auto`.
    ZIndex(Option<i32>),
    Inset(usize, LengthAuto),
    Width(Size),
    Height(Size),
    MinWidth(Size),
    MinHeight(Size),
    MaxWidth(Size),
    MaxHeight(Size),
    AspectRatio(Option<f32>),
    BoxSizing(BoxSizing),
    Float(Float),
    Clear(Clear),
    Contain(Contain),
    OverflowX(Overflow),
    OverflowY(Overflow),
    Margin(usize, LengthAuto),
    Padding(usize, Length),
    RowGap(Length),
    ColumnGap(Length),
    FlexDirection(FlexDirection),
    FlexWrap(FlexWrap),
    FlexLineCount(u16),
    FlexGrow(f32),
    FlexShrink(f32),
    FlexBasis(Size),
    JustifyContent(Option<Aligned<ContentAlign>>),
    AlignContent(Option<Aligned<ContentAlign>>),
    AlignItems(Option<Aligned<ItemAlign>>),
    AlignSelf(Option<Aligned<ItemAlign>>),
    JustifyItems(Option<Aligned<ItemAlign>>),
    JustifySelf(Option<Aligned<ItemAlign>>),
    GridTemplateColumns(Arc<[Track]>),
    GridTemplateRows(Arc<[Track]>),
    GridTemplateAreas(Option<Arc<GridAreas>>),
    GridAutoColumns(Arc<[TrackSize]>),
    GridAutoRows(Arc<[TrackSize]>),
    GridColumnStart(GridLine),
    GridColumnEnd(GridLine),
    GridRowStart(GridLine),
    GridRowEnd(GridLine),
    GridAutoFlow(GridAutoFlow),
    BackgroundColor(ColorValue),
    BackgroundImage(Option<Arc<[BgImage]>>),
    BackgroundPosition(Option<Arc<[(Length, Length)]>>),
    BackgroundSize(Option<Arc<[BgSize]>>),
    BackgroundRepeat(Option<Arc<[[BgRepeat; 2]]>>),
    BorderWidth(usize, Length),
    BorderStyle(usize, BorderStyle),
    BorderColor(usize, ColorValue),
    OutlineWidth(Length),
    OutlineStyle(BorderStyle),
    OutlineColor(ColorValue),
    OutlineOffset(Length),
    BorderRadius(usize, Length),
    BoxShadow(Arc<[Shadow]>),
    TextShadow(Arc<[Shadow]>),
    Opacity(f32),
    Isolation(Isolation),
    Effect(Option<Arc<[Arc<str>]>>),
    TransitionProperty(Arc<[TransitionProperty]>),
    TransitionDuration(Arc<[f32]>),
    TransitionDelay(Arc<[f32]>),
    TransitionTimingFunction(Arc<[Easing]>),
    AnimationName(Arc<[Option<Arc<str>>]>),
    AnimationDuration(Arc<[f32]>),
    AnimationTimingFunction(Arc<[Easing]>),
    AnimationDelay(Arc<[f32]>),
    AnimationIterationCount(Arc<[f32]>),
    AnimationDirection(Arc<[Direction]>),
    AnimationFillMode(Arc<[Fill]>),
    AnimationPlayState(Arc<[bool]>),
    Transform(Arc<[TransformFn]>),
    TransformOrigin(Length, Length),
    Color(ColorValue),
    FontFamily(Arc<[Arc<str>]>),
    FontSize(FontSizeValue),
    FontWeight(FontWeightValue),
    FontStyle(FontStyle),
    LineHeight(LineHeightValue),
    TextAlign(TextAlign),
    Direction(TextDirection),
    WhiteSpace(WhiteSpace),
    TextOverflow(TextOverflow),
    TextTransform(TextTransform),
    /// `normal` is 0.
    LetterSpacing(Length),
    TextDecorationLine(DecorationLines),
    TextDecorationColor(ColorValue),
    TextDecorationStyle(DecorationStyle),
    Visibility(Visibility),
    ObjectFit(ObjectFit),
    ObjectPosition((Length, Length)),
    ImageRendering(ImageRendering),
    Cursor(Arc<str>),
    PointerEvents(PointerEvents),
    /// `None` for `auto`: the parent's.
    UserSelect(Option<UserSelect>),
    TouchAction(TouchAction),
    ScrollbarWidth(ScrollbarWidth),
    ScrollbarColor(Option<(ColorValue, ColorValue)>),
    Fill(SvgFill),
    FillRule(FillRule),
    FillOpacity(f32),
    Stroke(SvgFill),
    StopColor(ColorValue),
    StopOpacity(f32),
    StrokeWidth(Length),
    StrokeLinecap(LineCap),
    TextAnchor(TextAnchor),
    DominantBaseline(DominantBaseline),
    StrokeLinejoin(LineJoin),
    StrokeMiterlimit(f32),
    ClipRule(FillRule),
    ClipPath(ClipPathValue),
    Mask(MaskValue),
    MaskType(MaskType),
    StrokeDasharray(Arc<[Length]>),
    StrokeDashoffset(Length),
    StrokeOpacity(f32),
    /// `--name: value`.
    Custom(Arc<str>, Arc<str>),
    /// A declaration whose value uses `var()`: parsed once the custom properties are known.
    Pending {
        name: &'static str,
        value: Arc<str>,
    },
}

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

/// Parses `name: value` into longhand declarations. The name is lowercase; the value has no `var()` (see
/// [`Decl::Pending`]).
/// [`parse`] for an svg presentation attribute, where a length can be a bare number of user units (`font-size="12"`).
pub fn parse_presentation(name: &str, toks: &[Token<'_>]) -> Result<Vec<Decl>, DeclError> {
    if name == "font-size"
        && let [t] = toks
        && let Tok::Number(v) = t.tok
        && v >= 0.0
    {
        return Ok(vec![Decl::FontSize(FontSizeValue::Length(Length::Px(v)))]);
    }
    parse(name, toks)
}

pub fn parse(name: &str, toks: &[Token<'_>]) -> Result<Vec<Decl>, DeclError> {
    let mut out = Vec::new();
    parse_onto(name, toks, &mut out)?;
    Ok(out)
}

/// [`parse`], appending to `out`, which an error leaves as it was.
pub fn parse_onto(name: &str, toks: &[Token<'_>], out: &mut Vec<Decl>) -> Result<(), DeclError> {
    let spec = lookup(name)?;
    let invalid = || DeclError::Invalid { syntax: spec.syntax };
    let mut i = Input::new(toks);
    let len = out.len();
    let parsed = match parse_into(name, &mut i, out) {
        Ok(()) if i.at_end() => Ok(()),
        Ok(()) => Err(invalid()),
        Err(e) => Err(e.unwrap_or_else(invalid)),
    };
    if parsed.is_err() {
        out.truncate(len);
    }
    parsed
}

/// `Err(None)` for "invalid value"; `Err(Some(..))` for a more specific reason.
fn parse_into(name: &str, i: &mut Input<'_, '_>, out: &mut Vec<Decl>) -> Result<(), Option<DeclError>> {
    macro_rules! kw {
        ($($s:literal => $v:expr),+ $(,)?) => {{
            match i.ident().map(lowercase).as_deref() {
                $(Some($s) => $v,)+
                _ => return Err(None),
            }
        }};
    }
    let push = |out: &mut Vec<Decl>, d: Decl| out.push(d);
    match name {
        "display" => {
            let d = match i.ident().map(lowercase).as_deref() {
                Some("none") => Display::None,
                Some("block") => Display::Block,
                Some("flow-root") => Display::FlowRoot,
                Some("flex") => Display::Flex,
                Some("grid") => Display::Grid,
                Some("inline") => Display::Inline,
                Some("inline-block" | "inline-flex" | "inline-grid") => {
                    return Err(Some(DeclError::UnsupportedValue {
                        reason: "inline boxes aren't supported; put the element in a flex row (display: flex on the parent) or give it width: fit-content",
                    }));
                }
                Some("contents" | "table" | "table-row" | "table-cell" | "list-item") => {
                    return Err(Some(DeclError::UnsupportedValue {
                        reason: "Sprig supports display: none | block | flow-root | flex | grid | inline",
                    }));
                }
                _ => return Err(None),
            };
            push(out, Decl::Display(d));
        }
        "position" => {
            let v = kw!("static" => Position::Static, "relative" => Position::Relative, "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                "sticky" => return Err(Some(DeclError::UnsupportedValue { reason: "sticky positioning isn't supported" })));
            push(out, Decl::Position(v));
        }
        "z-index" => {
            let z = if i.eat_ident("auto") {
                None
            } else {
                let n = i.number().filter(|v| v.fract() == 0.0).ok_or(None)?;
                Some(n.clamp(i32::MIN as f32, i32::MAX as f32) as i32)
            };
            push(out, Decl::ZIndex(z));
        }
        "inset" => four(i, Input::length_auto)?
            .into_iter()
            .enumerate()
            .for_each(|(s, v)| out.push(Decl::Inset(s, v))),
        "top" | "right" | "bottom" | "left" => push(out, Decl::Inset(side(name), i.length_auto().ok_or(None)?)),
        "width" => push(out, Decl::Width(i.size(false).ok_or(None)?)),
        "height" => push(out, Decl::Height(i.size(false).ok_or(None)?)),
        "min-width" => push(out, Decl::MinWidth(i.size(false).ok_or(None)?)),
        "min-height" => push(out, Decl::MinHeight(i.size(false).ok_or(None)?)),
        "max-width" => push(out, Decl::MaxWidth(i.size(true).ok_or(None)?)),
        "max-height" => push(out, Decl::MaxHeight(i.size(true).ok_or(None)?)),
        "aspect-ratio" => {
            let v = if i.eat_ident("auto") {
                None
            } else {
                let a = i.number().ok_or(None)?;
                let b = if i.eat(Tok::Delim('/')) {
                    i.number().ok_or(None)?
                } else {
                    1.0
                };
                if a <= 0.0 || b <= 0.0 {
                    return Err(None);
                }
                Some(a / b)
            };
            push(out, Decl::AspectRatio(v));
        }
        "box-sizing" => push(
            out,
            Decl::BoxSizing(kw!("content-box" => BoxSizing::ContentBox, "border-box" => BoxSizing::BorderBox)),
        ),
        "float" => {
            let v = match i.ident().map(lowercase).as_deref() {
                Some("none") => Float::None,
                Some("left") => Float::Left,
                Some("right") => Float::Right,
                Some("inline-start" | "inline-end") => {
                    return Err(Some(DeclError::UnsupportedValue {
                        reason: "logical float sides aren't supported; use float: left | right",
                    }));
                }
                _ => return Err(None),
            };
            push(out, Decl::Float(v));
        }
        "clear" => {
            let v = match i.ident().map(lowercase).as_deref() {
                Some("none") => Clear::None,
                Some("left") => Clear::Left,
                Some("right") => Clear::Right,
                Some("both") => Clear::Both,
                Some("inline-start" | "inline-end") => {
                    return Err(Some(DeclError::UnsupportedValue {
                        reason: "logical clear sides aren't supported; use clear: left | right | both",
                    }));
                }
                _ => return Err(None),
            };
            push(out, Decl::Clear(v));
        }
        "contain" => {
            let mut v = Contain::default();
            let mut seen = (false, false, false);
            loop {
                let Some(word) = i.ident().map(lowercase) else {
                    return Err(None);
                };
                match word.as_str() {
                    "none" | "content" if !(seen.0 || seen.1 || seen.2) && i.at_end() => {
                        let on = word == "content";
                        v = Contain { layout: on, paint: on };
                        break;
                    }
                    "layout" if !seen.0 => (v.layout, seen.0) = (true, true),
                    "paint" if !seen.1 => seen.1 = true,
                    "style" if !seen.2 => seen.2 = true,
                    "size" | "inline-size" | "strict" => {
                        return Err(Some(DeclError::UnsupportedValue {
                            reason: "size containment isn't supported; give the box a width and height instead",
                        }));
                    }
                    _ => return Err(None),
                }
                if word == "paint" {
                    v.paint = true;
                }
                if i.at_end() {
                    break;
                }
            }
            push(out, Decl::Contain(v));
        }
        "overflow" | "overflow-x" | "overflow-y" => {
            let x = overflow(i)?;
            let y = if name == "overflow" && !i.at_end() {
                overflow(i)?
            } else {
                x
            };
            match name {
                "overflow-x" => push(out, Decl::OverflowX(x)),
                "overflow-y" => push(out, Decl::OverflowY(x)),
                _ => {
                    push(out, Decl::OverflowX(x));
                    push(out, Decl::OverflowY(y));
                }
            }
        }
        "margin" => four(i, Input::length_auto)?
            .into_iter()
            .enumerate()
            .for_each(|(s, v)| out.push(Decl::Margin(s, v))),
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
            push(out, Decl::Margin(side(&name[7..]), i.length_auto().ok_or(None)?))
        }
        "padding" => four(i, non_negative)?
            .into_iter()
            .enumerate()
            .for_each(|(s, v)| out.push(Decl::Padding(s, v))),
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            push(out, Decl::Padding(side(&name[8..]), non_negative(i).ok_or(None)?))
        }
        "gap" => {
            let row = non_negative(i).ok_or(None)?;
            let col = if i.at_end() { row } else { non_negative(i).ok_or(None)? };
            push(out, Decl::RowGap(row));
            push(out, Decl::ColumnGap(col));
        }
        "row-gap" => push(out, Decl::RowGap(non_negative(i).ok_or(None)?)),
        "column-gap" => push(out, Decl::ColumnGap(non_negative(i).ok_or(None)?)),
        "flex" => {
            let (g, s, b) = if i.eat_ident("none") {
                (0.0, 0.0, Size::Auto)
            } else if i.eat_ident("auto") {
                (1.0, 1.0, Size::Auto)
            } else if i.eat_ident("initial") {
                (0.0, 1.0, Size::Auto)
            } else if let Some(g) = i.number() {
                let s = i.number().unwrap_or(1.0);
                let b = if i.at_end() {
                    Size::Length(Length::Percent(0.0))
                } else {
                    flex_basis(i).ok_or(None)?
                };
                (g, s, b)
            } else {
                (1.0, 1.0, flex_basis(i).ok_or(None)?)
            };
            push(out, Decl::FlexGrow(g));
            push(out, Decl::FlexShrink(s));
            push(out, Decl::FlexBasis(b));
        }
        "flex-direction" => push(out, Decl::FlexDirection(flex_direction(i)?)),
        "flex-wrap" => push(out, Decl::FlexWrap(flex_wrap(i)?)),
        "flex-flow" => {
            while !i.at_end() {
                if let Some(Tok::Ident(s)) = i.peek() {
                    if s.contains("wrap") || s.eq_ignore_ascii_case("balance") {
                        push(out, Decl::FlexWrap(flex_wrap(i)?));
                    } else {
                        push(out, Decl::FlexDirection(flex_direction(i)?));
                    }
                } else {
                    return Err(None);
                }
            }
        }
        "flex-line-count" => {
            let n = i.number().filter(|v| *v >= 1.0 && v.fract() == 0.0).ok_or(None)?;
            push(out, Decl::FlexLineCount(n.min(f32::from(u16::MAX)) as u16));
        }
        "flex-grow" => push(out, Decl::FlexGrow(i.number().filter(|v| *v >= 0.0).ok_or(None)?)),
        "flex-shrink" => push(out, Decl::FlexShrink(i.number().filter(|v| *v >= 0.0).ok_or(None)?)),
        "flex-basis" => push(out, Decl::FlexBasis(flex_basis(i).ok_or(None)?)),
        "justify-content" => push(out, Decl::JustifyContent(content_align(i)?)),
        "align-content" => push(out, Decl::AlignContent(content_align(i)?)),
        "align-items" => push(out, Decl::AlignItems(item_align(i)?)),
        "align-self" => push(
            out,
            Decl::AlignSelf(if i.eat_ident("auto") { None } else { item_align(i)? }),
        ),
        "justify-items" => push(out, Decl::JustifyItems(item_align(i)?)),
        "justify-self" => push(
            out,
            Decl::JustifySelf(if i.eat_ident("auto") { None } else { item_align(i)? }),
        ),
        "place-content" => {
            let a = content_align(i)?;
            let j = if i.at_end() { a } else { content_align(i)? };
            push(out, Decl::AlignContent(a));
            push(out, Decl::JustifyContent(j));
        }
        "place-items" => {
            let a = item_align(i)?;
            let j = if i.at_end() { a } else { item_align(i)? };
            push(out, Decl::AlignItems(a));
            push(out, Decl::JustifyItems(j));
        }
        "place-self" => {
            let a = if i.eat_ident("auto") { None } else { item_align(i)? };
            let j = if i.at_end() {
                a
            } else if i.eat_ident("auto") {
                None
            } else {
                item_align(i)?
            };
            push(out, Decl::AlignSelf(a));
            push(out, Decl::JustifySelf(j));
        }
        "grid-template-columns" => push(out, Decl::GridTemplateColumns(track_list(i).ok_or(None)?.into())),
        "grid-template-rows" => push(out, Decl::GridTemplateRows(track_list(i).ok_or(None)?.into())),
        "grid-auto-columns" => push(out, Decl::GridAutoColumns(track_sizes(i).ok_or(None)?.into())),
        "grid-auto-rows" => push(out, Decl::GridAutoRows(track_sizes(i).ok_or(None)?.into())),
        "grid-template-areas" => push(out, Decl::GridTemplateAreas(grid_areas(i).ok_or(None)?)),
        "grid-template" => {
            let t = grid_template(i).ok_or(None)?;
            push(out, Decl::GridTemplateRows(t.rows.into()));
            push(out, Decl::GridTemplateColumns(t.columns.into()));
            push(out, Decl::GridTemplateAreas(t.areas));
        }
        "grid-area" => {
            let mut lines = vec![grid_line(i).ok_or(None)?];
            while lines.len() < 4 && i.eat(Tok::Delim('/')) {
                lines.push(grid_line(i).ok_or(None)?);
            }
            // A side left out copies a name given for the side opposite (rows from rows, columns from columns,
            // the column start from the row start), and is auto otherwise.
            let copy = |l: &GridLine| l.ident().cloned().unwrap_or(GridLine::Auto);
            let row_start = lines[0].clone();
            let column_start = lines.get(1).cloned().unwrap_or_else(|| copy(&row_start));
            let row_end = lines.get(2).cloned().unwrap_or_else(|| copy(&row_start));
            let column_end = lines.get(3).cloned().unwrap_or_else(|| copy(&column_start));
            push(out, Decl::GridRowStart(row_start));
            push(out, Decl::GridColumnStart(column_start));
            push(out, Decl::GridRowEnd(row_end));
            push(out, Decl::GridColumnEnd(column_end));
        }
        "grid-column" | "grid-row" => {
            let start = grid_line(i).ok_or(None)?;
            let end = if i.eat(Tok::Delim('/')) {
                grid_line(i).ok_or(None)?
            } else {
                start.ident().cloned().unwrap_or(GridLine::Auto)
            };
            if name == "grid-column" {
                push(out, Decl::GridColumnStart(start));
                push(out, Decl::GridColumnEnd(end));
            } else {
                push(out, Decl::GridRowStart(start));
                push(out, Decl::GridRowEnd(end));
            }
        }
        "grid-column-start" => push(out, Decl::GridColumnStart(grid_line(i).ok_or(None)?)),
        "grid-column-end" => push(out, Decl::GridColumnEnd(grid_line(i).ok_or(None)?)),
        "grid-row-start" => push(out, Decl::GridRowStart(grid_line(i).ok_or(None)?)),
        "grid-row-end" => push(out, Decl::GridRowEnd(grid_line(i).ok_or(None)?)),
        "grid-auto-flow" => {
            let col = match i.ident().map(lowercase).as_deref() {
                Some("row") => false,
                Some("column") => true,
                Some("dense") => false,
                _ => return Err(None),
            };
            let dense = i.eat_ident("dense");
            push(
                out,
                Decl::GridAutoFlow(match (col, dense) {
                    (false, false) => GridAutoFlow::Row,
                    (true, false) => GridAutoFlow::Column,
                    (false, true) => GridAutoFlow::RowDense,
                    (true, true) => GridAutoFlow::ColumnDense,
                }),
            );
        }
        "background-color" => push(out, Decl::BackgroundColor(i.color().ok_or(None)?)),
        "background" | "background-image" => {
            let shorthand = name == "background";
            if i.eat_ident("none") {
                push(out, Decl::BackgroundImage(None));
                if shorthand {
                    push(out, Decl::BackgroundColor(ColorValue::Color(Color::TRANSPARENT)));
                    push(out, Decl::BackgroundPosition(None));
                    push(out, Decl::BackgroundSize(None));
                    push(out, Decl::BackgroundRepeat(None));
                }
                return Ok(());
            }
            // Layers split by commas, the first on top, each a gradient or an image's url(); `background`'s can also have a position,
            // a size after it and a repeat, and its last a color, or be only one.
            if i.ends_in_comma() {
                return Err(None);
            }
            let mut layers = Vec::new();
            let (mut positions, mut sizes, mut repeats) = (Vec::new(), Vec::new(), Vec::new());
            let mut color = None;
            while !i.at_end() {
                if color.is_some() {
                    // Only the last layer has a color.
                    return Err(None);
                }
                let mut part = i.until_comma();
                if part.at_end() {
                    return Err(None);
                }
                let (mut image, mut at, mut size, mut repeat) = (None, None, None, None);
                while !part.at_end() {
                    if image.is_none()
                        && let Some(url) = take_url(&mut part)
                    {
                        let url = url?;
                        if url.is_empty() {
                            return Err(None);
                        }
                        image = Some(BgImage::Url(url.into()));
                        continue;
                    }
                    if let Some(Tok::Function(f)) = part.peek()
                        && lowercase(f).ends_with("gradient")
                        && image.is_none()
                    {
                        part.next();
                        let g = gradient(f, &mut part.args().ok_or(None)?).ok_or(None)?;
                        image = Some(BgImage::Gradient(g));
                        continue;
                    }
                    if !shorthand {
                        return Err(None);
                    }
                    if at.is_none()
                        && let Some(p) = position(&mut part)
                    {
                        at = Some(p);
                        if part.eat(Tok::Delim('/')) {
                            size = Some(bg_size(&mut part).ok_or(None)?);
                        }
                    } else if repeat.is_none()
                        && let Some(r) = bg_repeat(&mut part)?
                    {
                        repeat = Some(r);
                    } else if color.is_none()
                        && let Some(c) = part.color()
                    {
                        color = Some(c);
                    } else {
                        return Err(None);
                    }
                }
                if let Some(g) = image {
                    layers.push(g);
                    positions.push(at.unwrap_or(BG_ORIGIN));
                    sizes.push(size.unwrap_or(BgSize::AUTO));
                    repeats.push(repeat.unwrap_or_default());
                }
            }
            push(out, Decl::BackgroundImage((!layers.is_empty()).then(|| layers.into())));
            if shorthand {
                push(
                    out,
                    Decl::BackgroundColor(color.unwrap_or(ColorValue::Color(Color::TRANSPARENT))),
                );
                push(out, Decl::BackgroundPosition(layer_list(positions, BG_ORIGIN)));
                push(out, Decl::BackgroundSize(layer_list(sizes, BgSize::AUTO)));
                push(out, Decl::BackgroundRepeat(layer_list(repeats, [BgRepeat::Repeat; 2])));
            }
        }
        "background-position" | "background-size" | "background-repeat" => {
            if i.ends_in_comma() {
                return Err(None);
            }
            let (mut positions, mut sizes, mut repeats) = (Vec::new(), Vec::new(), Vec::new());
            while !i.at_end() {
                let mut part = i.until_comma();
                match name {
                    "background-position" => {
                        positions.push(position(&mut part).ok_or(None)?);
                        if edge_offsets(&mut part) {
                            return Err(Some(DeclError::UnsupportedValue { reason: EDGE_OFFSETS }));
                        }
                    }
                    "background-size" => sizes.push(bg_size(&mut part).ok_or(None)?),
                    _ => repeats.push(bg_repeat(&mut part)?.ok_or(None)?),
                }
                if !part.at_end() {
                    return Err(None);
                }
            }
            push(
                out,
                match name {
                    "background-position" => Decl::BackgroundPosition(layer_list(positions, BG_ORIGIN)),
                    "background-size" => Decl::BackgroundSize(layer_list(sizes, BgSize::AUTO)),
                    _ => Decl::BackgroundRepeat(layer_list(repeats, [BgRepeat::Repeat; 2])),
                },
            );
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let mut width = None;
            let mut style = None;
            let mut color = None;
            while !i.at_end() {
                if let Some(l) = i.length_no_percent() {
                    width = Some(l);
                } else if let Some(s) = border_style_opt(i)? {
                    style = Some(s);
                } else if let Some(c) = i.color() {
                    color = Some(c);
                } else {
                    return Err(None);
                }
            }
            let sides: &[usize] = if name == "border" {
                &[0, 1, 2, 3]
            } else {
                &[side(&name[7..])]
            };
            for &s in sides {
                push(out, Decl::BorderWidth(s, width.unwrap_or(Length::Px(3.0))));
                push(out, Decl::BorderStyle(s, style.unwrap_or(BorderStyle::None)));
                push(out, Decl::BorderColor(s, color.unwrap_or(ColorValue::CurrentColor)));
            }
        }
        "outline" => {
            let (mut width, mut style, mut color) = (None, None, None);
            while !i.at_end() {
                if width.is_none()
                    && let Some(l) = i.length_no_percent()
                {
                    width = Some(l);
                } else if style.is_none()
                    && let Some(s) = outline_style_opt(i)?
                {
                    style = Some(s);
                } else if color.is_none()
                    && let Some(c) = outline_color_opt(i)?
                {
                    color = Some(c);
                } else {
                    return Err(None);
                }
            }
            push(out, Decl::OutlineWidth(width.unwrap_or(Length::Px(3.0))));
            push(out, Decl::OutlineStyle(style.unwrap_or(BorderStyle::None)));
            push(out, Decl::OutlineColor(color.unwrap_or(ColorValue::CurrentColor)));
        }
        "outline-width" => push(out, Decl::OutlineWidth(i.length_no_percent().ok_or(None)?)),
        "outline-style" => push(out, Decl::OutlineStyle(outline_style_opt(i)?.ok_or(None)?)),
        "outline-color" => push(out, Decl::OutlineColor(outline_color_opt(i)?.ok_or(None)?)),
        "outline-offset" => push(out, Decl::OutlineOffset(i.length_no_percent().ok_or(None)?)),
        "border-width" => four(i, Input::length_no_percent)?
            .into_iter()
            .enumerate()
            .for_each(|(s, v)| out.push(Decl::BorderWidth(s, v))),
        "border-style" => {
            // Keeping why a keyword was refused, as the longhands do.
            let mut refused = None;
            let styles = four(i, |i| border_style_opt(i).map_err(|e| refused = e).ok().flatten());
            let styles = styles.map_err(|e| refused.or(e))?;
            for (s, v) in styles.into_iter().enumerate() {
                out.push(Decl::BorderStyle(s, v));
            }
        }
        "border-color" => four(i, Input::color)?
            .into_iter()
            .enumerate()
            .for_each(|(s, v)| out.push(Decl::BorderColor(s, v))),
        "border-radius" => {
            let v = four(i, non_negative)?;
            if i.eat(Tok::Delim('/')) {
                return Err(Some(DeclError::UnsupportedValue {
                    reason: "elliptical corners (`/`) aren't supported; give one radius per corner",
                }));
            }
            // border-radius goes clockwise from top-left, like the sides from top.
            v.into_iter()
                .enumerate()
                .for_each(|(c, l)| out.push(Decl::BorderRadius(c, l)));
        }
        _ if name.starts_with("border-") && name.ends_with("-radius") => {
            let corner = match &name[7..name.len() - 7] {
                "top-left" => 0,
                "top-right" => 1,
                "bottom-right" => 2,
                "bottom-left" => 3,
                _ => return Err(None),
            };
            push(out, Decl::BorderRadius(corner, non_negative(i).ok_or(None)?));
        }
        _ if name.starts_with("border-") => {
            let rest = &name[7..];
            let (s, what) = rest.split_once('-').ok_or(None)?;
            let s = side(s);
            match what {
                "width" => push(out, Decl::BorderWidth(s, i.length_no_percent().ok_or(None)?)),
                "style" => push(out, Decl::BorderStyle(s, border_style_opt(i)?.ok_or(None)?)),
                "color" => push(out, Decl::BorderColor(s, i.color().ok_or(None)?)),
                _ => return Err(None),
            }
        }
        "box-shadow" => push(out, Decl::BoxShadow(shadows(i).ok_or(None)?)),
        "text-shadow" => push(out, Decl::TextShadow(text_shadows(i).ok_or(None)?)),
        "opacity" => {
            let v = match i.next() {
                Some(Tok::Number(v)) => v,
                Some(Tok::Percentage(p)) => p / 100.0,
                _ => return Err(None),
            };
            push(out, Decl::Opacity(v.clamp(0.0, 1.0)));
        }
        "isolation" => push(
            out,
            Decl::Isolation(kw!("auto" => Isolation::Auto, "isolate" => Isolation::Isolate)),
        ),
        "effect" => {
            let v = if i.eat_ident("none") {
                None
            } else {
                Some(comma_list(i, |i| match i.next()? {
                    Tok::Ident(s) if !is_wide_keyword(s) && !s.eq_ignore_ascii_case("none") => Some(Arc::from(s)),
                    _ => None,
                })?)
            };
            push(out, Decl::Effect(v));
        }
        "color" => push(out, Decl::Color(i.color().ok_or(None)?)),
        "transition-property" => {
            let v = if i.eat_ident("none") {
                Arc::from([])
            } else {
                comma_list(i, |i| match i.ident()? {
                    s if s.eq_ignore_ascii_case("none") => None,
                    s => transition_property(s),
                })?
            };
            push(out, Decl::TransitionProperty(v));
        }
        "transition-duration" => push(
            out,
            Decl::TransitionDuration(comma_list(i, |i| time(i).filter(|t| *t >= 0.0))?),
        ),
        "transition-delay" => push(out, Decl::TransitionDelay(comma_list(i, time)?)),
        "transition-timing-function" => push(out, Decl::TransitionTimingFunction(comma_list_err(i, easing)?)),
        "transition-behavior" => {
            // Only properties that change in steps behave differently, and Sprig transitions none of those.
            comma_list(i, |i| match i.ident().map(lowercase).as_deref() {
                Some("normal" | "allow-discrete") => Some(()),
                _ => None,
            })?;
        }
        "transition" => {
            let t = transition_shorthand(i)?;
            out.extend([
                Decl::TransitionProperty(t.property),
                Decl::TransitionDuration(t.duration),
                Decl::TransitionDelay(t.delay),
                Decl::TransitionTimingFunction(t.easing),
            ]);
        }
        "animation-name" => push(out, Decl::AnimationName(comma_list(i, animation_name)?)),
        "animation-duration" => push(
            out,
            Decl::AnimationDuration(comma_list(i, |i| {
                if i.eat_ident("auto") {
                    Some(0.0)
                } else {
                    time(i).filter(|t| *t >= 0.0)
                }
            })?),
        ),
        "animation-timing-function" => push(out, Decl::AnimationTimingFunction(comma_list_err(i, easing)?)),
        "animation-delay" => push(out, Decl::AnimationDelay(comma_list(i, time)?)),
        "animation-iteration-count" => push(out, Decl::AnimationIterationCount(comma_list(i, iteration_count)?)),
        "animation-direction" => push(
            out,
            Decl::AnimationDirection(comma_list(i, |i| Direction::named(&lowercase(i.ident()?)))?),
        ),
        "animation-fill-mode" => push(
            out,
            Decl::AnimationFillMode(comma_list(i, |i| Fill::named(&lowercase(i.ident()?)))?),
        ),
        "animation-play-state" => push(out, Decl::AnimationPlayState(comma_list(i, play_state)?)),
        "animation" => {
            let a = animation_shorthand(i)?;
            out.extend([
                Decl::AnimationName(a.name),
                Decl::AnimationDuration(a.duration),
                Decl::AnimationTimingFunction(a.easing),
                Decl::AnimationDelay(a.delay),
                Decl::AnimationIterationCount(a.iterations),
                Decl::AnimationDirection(a.direction),
                Decl::AnimationFillMode(a.fill),
                Decl::AnimationPlayState(a.paused),
            ]);
        }
        "transform" => push(out, Decl::Transform(transform_list(i).ok_or(None)?)),
        "transform-origin" => {
            let axis = |i: &mut Input<'_, '_>| -> Option<(Length, Option<bool>)> {
                // The keyword's axis: `Some(true)` for x only, `Some(false)` for y only.
                let kw = |v: f32, x: Option<bool>| Some((Length::Percent(v), x));
                if let Some(l) = i.length() {
                    return Some((l, None));
                }
                match lowercase(i.ident()?).as_str() {
                    "left" => kw(0.0, Some(true)),
                    "right" => kw(100.0, Some(true)),
                    "top" => kw(0.0, Some(false)),
                    "bottom" => kw(100.0, Some(false)),
                    "center" => kw(50.0, None),
                    _ => None,
                }
            };
            let (a, ax) = axis(i).ok_or(None)?;
            let (b, bx) = if i.at_end() {
                (Length::Percent(50.0), None)
            } else {
                axis(i).ok_or(None)?
            };
            // `top left` names y first.
            let (x, y) = if ax == Some(false) || bx == Some(true) {
                (b, a)
            } else {
                (a, b)
            };
            push(out, Decl::TransformOrigin(x, y));
        }
        "fill" | "stroke" => {
            let paint = if i.eat_ident("none") {
                SvgFill::None
            } else if let Some(url) = take_url(i) {
                let id = url?.strip_prefix('#').ok_or(None)?;
                let fallback = if i.at_end() || i.eat_ident("none") {
                    None
                } else {
                    Some(i.color().ok_or(None)?)
                };
                SvgFill::Url {
                    id: id.into(),
                    fallback,
                }
            } else {
                SvgFill::Color(i.color().ok_or(None)?)
            };
            push(
                out,
                if name == "fill" {
                    Decl::Fill(paint)
                } else {
                    Decl::Stroke(paint)
                },
            );
        }
        "stop-color" => push(out, Decl::StopColor(i.color().ok_or(None)?)),
        "fill-opacity" | "stroke-opacity" | "stop-opacity" => {
            let v = match i.next() {
                Some(Tok::Number(v)) => v,
                Some(Tok::Percentage(p)) => p / 100.0,
                _ => return Err(None),
            }
            .clamp(0.0, 1.0);
            push(
                out,
                match name {
                    "fill-opacity" => Decl::FillOpacity(v),
                    "stroke-opacity" => Decl::StrokeOpacity(v),
                    _ => Decl::StopOpacity(v),
                },
            );
        }
        "fill-rule" => push(
            out,
            Decl::FillRule(kw!("nonzero" => FillRule::NonZero, "evenodd" => FillRule::EvenOdd)),
        ),
        "clip-rule" => push(
            out,
            Decl::ClipRule(kw!("nonzero" => FillRule::NonZero, "evenodd" => FillRule::EvenOdd)),
        ),
        "clip-path" => push(out, Decl::ClipPath(clip_path(i).ok_or(None)?)),
        "mask" | "mask-image" => push(out, Decl::Mask(mask(i)?)),
        "mask-type" => push(
            out,
            Decl::MaskType(kw!("luminance" => MaskType::Luminance, "alpha" => MaskType::Alpha)),
        ),
        // A bare number is user units, as SVG allows.
        "stroke-width" => match i.peek() {
            Some(Tok::Number(v)) if v >= 0.0 => {
                i.next();
                push(out, Decl::StrokeWidth(Length::Px(v)));
            }
            _ => push(out, Decl::StrokeWidth(non_negative(i).ok_or(None)?)),
        },
        "stroke-dasharray" => {
            if i.eat_ident("none") {
                push(out, Decl::StrokeDasharray(Arc::from([])));
            } else {
                // Commas or spaces between, as SVG allows.
                let mut v = Vec::new();
                while !i.at_end() {
                    let l = user_length(i)
                        .filter(|l| !matches!(l, Length::Px(p) if *p < 0.0))
                        .ok_or(None)?;
                    v.push(l);
                    i.eat(Tok::Comma);
                }
                if v.is_empty() {
                    return Err(None);
                }
                push(out, Decl::StrokeDasharray(v.into()));
            }
        }
        "stroke-dashoffset" => push(out, Decl::StrokeDashoffset(user_length(i).ok_or(None)?)),
        "text-anchor" => push(
            out,
            Decl::TextAnchor(
                kw!("start" => TextAnchor::Start, "middle" => TextAnchor::Middle, "end" => TextAnchor::End),
            ),
        ),
        "dominant-baseline" => push(
            out,
            Decl::DominantBaseline(kw!(
                "auto" => DominantBaseline::Alphabetic,
                "alphabetic" => DominantBaseline::Alphabetic,
                "middle" => DominantBaseline::Middle,
                "central" => DominantBaseline::Central,
                "hanging" => DominantBaseline::Hanging,
                "text-top" => DominantBaseline::TextTop,
                "text-before-edge" => DominantBaseline::TextTop,
                "text-bottom" => DominantBaseline::TextBottom,
                "text-after-edge" => DominantBaseline::TextBottom,
                "ideographic" => DominantBaseline::TextBottom
            )),
        ),
        "stroke-linecap" => push(
            out,
            Decl::StrokeLinecap(kw!("butt" => LineCap::Butt, "round" => LineCap::Round, "square" => LineCap::Square)),
        ),
        "stroke-linejoin" => push(
            out,
            Decl::StrokeLinejoin(
                kw!("miter" => LineJoin::Miter, "round" => LineJoin::Round, "bevel" => LineJoin::Bevel),
            ),
        ),
        "stroke-miterlimit" => match i.next() {
            Some(Tok::Number(v)) if v >= 1.0 => push(out, Decl::StrokeMiterlimit(v)),
            _ => return Err(None),
        },
        "font-family" => {
            let mut families: Vec<Arc<str>> = Vec::new();
            while !i.at_end() {
                let mut part = i.until_comma();
                let name = match part.peek() {
                    Some(Tok::Str(s)) => {
                        part.next();
                        s.to_string()
                    }
                    _ => {
                        let mut words = Vec::new();
                        while let Some(w) = part.ident() {
                            words.push(w);
                        }
                        words.join(" ")
                    }
                };
                if name.is_empty() || !part.at_end() {
                    return Err(None);
                }
                families.push(name.into());
            }
            push(out, Decl::FontFamily(families.into()));
        }
        "font-size" => {
            let v = if let Some(l) = non_negative(i) {
                FontSizeValue::Length(l)
            } else {
                kw!("xx-small" => FontSizeValue::Px(9.0), "x-small" => FontSizeValue::Px(10.0), "small" => FontSizeValue::Px(13.0),
                    "medium" => FontSizeValue::Px(16.0), "large" => FontSizeValue::Px(18.0), "x-large" => FontSizeValue::Px(24.0),
                    "xx-large" => FontSizeValue::Px(32.0), "xxx-large" => FontSizeValue::Px(48.0),
                    "smaller" => FontSizeValue::Smaller, "larger" => FontSizeValue::Larger)
            };
            push(out, Decl::FontSize(v));
        }
        "font-weight" => {
            let v = if let Some(n) = i.number() {
                if !(1.0..=1000.0).contains(&n) {
                    return Err(None);
                }
                FontWeightValue::Absolute(n as u16)
            } else {
                kw!("normal" => FontWeightValue::Absolute(400), "bold" => FontWeightValue::Absolute(700),
                    "bolder" => FontWeightValue::Bolder, "lighter" => FontWeightValue::Lighter)
            };
            push(out, Decl::FontWeight(v));
        }
        "font-style" => push(
            out,
            Decl::FontStyle(
                kw!("normal" => FontStyle::Normal, "italic" => FontStyle::Italic, "oblique" => FontStyle::Italic),
            ),
        ),
        "font" => {
            // Style and weight in either order, or `normal`s, then the size, line height and family. What
            // isn't given is reset, as CSS has it.
            let (mut style, mut weight) = (None, None);
            for _ in 0..4 {
                match i.peek() {
                    Some(Tok::Ident(v)) => {
                        match lowercase(v).as_str() {
                            "normal" => {}
                            "italic" | "oblique" if style.is_none() => style = Some(FontStyle::Italic),
                            "bold" if weight.is_none() => weight = Some(FontWeightValue::Absolute(700)),
                            "bolder" if weight.is_none() => weight = Some(FontWeightValue::Bolder),
                            "lighter" if weight.is_none() => weight = Some(FontWeightValue::Lighter),
                            "small-caps" => {
                                return Err(Some(DeclError::UnsupportedValue {
                                    reason: "Sprig doesn't draw small capitals; use text-transform: uppercase and a smaller font-size",
                                }));
                            }
                            "ultra-condensed" | "extra-condensed" | "condensed" | "semi-condensed"
                            | "semi-expanded" | "expanded" | "extra-expanded" | "ultra-expanded" => {
                                return Err(Some(DeclError::UnsupportedValue {
                                    reason: "Sprig doesn't stretch fonts; name a condensed or expanded family instead",
                                }));
                            }
                            "caption" | "icon" | "menu" | "message-box" | "small-caption" | "status-bar" => {
                                return Err(Some(DeclError::UnsupportedValue {
                                    reason: "system fonts aren't read; give a size and a family",
                                }));
                            }
                            _ => break,
                        }
                        i.next();
                    }
                    Some(Tok::Number(n)) if weight.is_none() && n != 0.0 => {
                        if !(1.0..=1000.0).contains(&n) {
                            return Err(None);
                        }
                        weight = Some(FontWeightValue::Absolute(n as u16));
                        i.next();
                    }
                    _ => break,
                }
            }
            push(out, Decl::FontStyle(style.unwrap_or(FontStyle::Normal)));
            push(out, Decl::FontWeight(weight.unwrap_or(FontWeightValue::Absolute(400))));
            parse_into("font-size", i, out)?;
            if i.eat(Tok::Delim('/')) {
                parse_into("line-height", i, out)?;
            } else {
                push(out, Decl::LineHeight(LineHeightValue::Normal));
            }
            if i.at_end() {
                return Err(None);
            }
            parse_into("font-family", i, out)?;
        }
        "line-height" => {
            let v = if i.eat_ident("normal") {
                LineHeightValue::Normal
            } else if let Some(n) = i.number() {
                LineHeightValue::Number(n.max(0.0))
            } else {
                LineHeightValue::Length(non_negative(i).ok_or(None)?)
            };
            push(out, Decl::LineHeight(v));
        }
        "text-align" => push(
            out,
            Decl::TextAlign(
                kw!("start" => TextAlign::Start, "end" => TextAlign::End, "left" => TextAlign::Left,
            "right" => TextAlign::Right, "center" => TextAlign::Center,
            "-webkit-left" => TextAlign::LegacyLeft, "-moz-left" => TextAlign::LegacyLeft,
            "-webkit-right" => TextAlign::LegacyRight, "-moz-right" => TextAlign::LegacyRight,
            "-webkit-center" => TextAlign::LegacyCenter, "-moz-center" => TextAlign::LegacyCenter,
            "justify" => return Err(Some(DeclError::Planned { milestone: "M1" }))),
            ),
        ),
        "direction" => push(
            out,
            Decl::Direction(kw!("ltr" => TextDirection::Ltr, "rtl" => TextDirection::Rtl)),
        ),
        "letter-spacing" => {
            let v = if i.eat_ident("normal") {
                Length::ZERO
            } else {
                i.length().ok_or(None)?
            };
            push(out, Decl::LetterSpacing(v));
        }
        "text-transform" => {
            if let Some(Tok::Ident(v)) = i.peek()
                && matches!(lowercase(v).as_str(), "full-width" | "full-size-kana" | "math-auto")
            {
                return Err(Some(DeclError::UnsupportedValue {
                    reason: "Sprig's text transforms are none, uppercase, lowercase and capitalize",
                }));
            }
            push(
                out,
                Decl::TextTransform(
                    kw!("none" => TextTransform::None, "uppercase" => TextTransform::Uppercase,
                "lowercase" => TextTransform::Lowercase, "capitalize" => TextTransform::Capitalize),
                ),
            );
        }
        "text-decoration" => {
            let (mut lines, mut color, mut style) = (None, None, None);
            while !i.at_end() {
                if let Some(l) = decoration_lines_opt(i)? {
                    if lines.replace(l).is_some() {
                        return Err(None);
                    }
                } else if let Some(s) = decoration_style_opt(i) {
                    if style.replace(s).is_some() {
                        return Err(None);
                    }
                } else if let Some(c) = i.color() {
                    if color.replace(c).is_some() {
                        return Err(None);
                    }
                } else {
                    return Err(None);
                }
            }
            push(out, Decl::TextDecorationLine(lines.unwrap_or_default()));
            push(
                out,
                Decl::TextDecorationColor(color.unwrap_or(ColorValue::CurrentColor)),
            );
            push(out, Decl::TextDecorationStyle(style.unwrap_or_default()));
        }
        "text-decoration-line" => push(out, Decl::TextDecorationLine(decoration_lines_opt(i)?.ok_or(None)?)),
        "text-decoration-color" => push(out, Decl::TextDecorationColor(i.color().ok_or(None)?)),
        "text-decoration-style" => push(out, Decl::TextDecorationStyle(decoration_style_opt(i).ok_or(None)?)),
        "text-overflow" => {
            if matches!(i.peek(), Some(Tok::Str(_))) {
                return Err(Some(DeclError::UnsupportedValue {
                    reason: "Sprig ends an overflowing line with `…` or nothing; use `ellipsis`",
                }));
            }
            push(
                out,
                Decl::TextOverflow(kw!("clip" => TextOverflow::Clip, "ellipsis" => TextOverflow::Ellipsis)),
            );
        }
        "white-space" => push(
            out,
            Decl::WhiteSpace(kw!("normal" => WhiteSpace::Normal, "nowrap" => WhiteSpace::NoWrap,
            "pre" => WhiteSpace::Pre, "pre-wrap" => WhiteSpace::PreWrap, "pre-line" => WhiteSpace::PreWrap,
            "break-spaces" => WhiteSpace::PreWrap)),
        ),
        "object-fit" => push(
            out,
            Decl::ObjectFit(kw!("fill" => ObjectFit::Fill, "contain" => ObjectFit::Contain,
            "cover" => ObjectFit::Cover, "none" => ObjectFit::None, "scale-down" => ObjectFit::ScaleDown)),
        ),
        "object-position" => {
            let at = position(i).ok_or(None)?;
            if edge_offsets(i) {
                return Err(Some(DeclError::UnsupportedValue { reason: EDGE_OFFSETS }));
            }
            push(out, Decl::ObjectPosition(at));
        }
        "image-rendering" => push(
            out,
            Decl::ImageRendering(kw!("auto" => ImageRendering::Auto, "smooth" => ImageRendering::Auto,
            "high-quality" => ImageRendering::Auto, "pixelated" => ImageRendering::Pixelated,
            "crisp-edges" => ImageRendering::Pixelated)),
        ),
        "visibility" => push(
            out,
            Decl::Visibility(
                kw!("visible" => Visibility::Visible, "hidden" => Visibility::Hidden, "collapse" => Visibility::Hidden),
            ),
        ),
        "cursor" => push(out, Decl::Cursor(i.ident().ok_or(None)?.to_ascii_lowercase().into())),
        "pointer-events" => push(
            out,
            Decl::PointerEvents(kw!("auto" => PointerEvents::Auto, "none" => PointerEvents::None)),
        ),
        "user-select" => push(
            out,
            Decl::UserSelect(kw!("auto" => None, "none" => Some(UserSelect::None), "text" => Some(UserSelect::Text))),
        ),
        "touch-action" => push(out, Decl::TouchAction(touch_action(i)?)),
        "scrollbar-width" => push(
            out,
            Decl::ScrollbarWidth(
                kw!("auto" => ScrollbarWidth::Auto, "thin" => ScrollbarWidth::Thin, "none" => ScrollbarWidth::None),
            ),
        ),
        "scrollbar-color" => {
            let colors = if i.eat_ident("auto") {
                None
            } else {
                Some((i.color().ok_or(None)?, i.color().ok_or(None)?))
            };
            push(out, Decl::ScrollbarColor(colors))
        }
        _ => return Err(None),
    }
    Ok(())
}

/// A comma-separated list, none of it empty.
fn comma_list<T>(
    i: &mut Input<'_, '_>,
    item: impl Fn(&mut Input<'_, '_>) -> Option<T>,
) -> Result<Arc<[T]>, Option<DeclError>> {
    comma_list_err(i, |i| item(i).ok_or(None))
}

/// [`comma_list`] with an item that can say why it's wrong.
fn comma_list_err<T>(
    i: &mut Input<'_, '_>,
    item: impl Fn(&mut Input<'_, '_>) -> Result<T, Option<DeclError>>,
) -> Result<Arc<[T]>, Option<DeclError>> {
    if i.ends_in_comma() {
        return Err(None);
    }
    let mut out = Vec::new();
    while !i.at_end() {
        let mut part = i.until_comma();
        out.push(item(&mut part)?);
        if !part.at_end() {
            return Err(None);
        }
    }
    if out.is_empty() {
        return Err(None);
    }
    Ok(out.into())
}

/// A `<time>` in seconds: `s` or `ms` (a bare number isn't one, not even 0).
fn time(i: &mut Input<'_, '_>) -> Option<f32> {
    let Some(Tok::Dimension(v, unit)) = i.peek() else {
        return None;
    };
    let v = match lowercase(unit).as_ref() {
        "s" => v,
        "ms" => v / 1000.0,
        _ => return None,
    };
    i.next();
    Some(v)
}

/// A `transition-property` name other than `none`: one Sprig animates, or one it doesn't (reported, see
/// [`crate::sheet`]). The CSS-wide keywords aren't names.
fn transition_property(name: &str) -> Option<TransitionProperty> {
    if name.starts_with("--") && name.len() > 2 {
        return Some(TransitionProperty::Custom(Arc::from(name)));
    }
    let name = lowercase(name);
    if matches!(
        name.as_ref(),
        "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default"
    ) {
        return None;
    }
    Some(match name.as_ref() {
        "all" => TransitionProperty::All,
        n => match Animatable::from_name(n) {
            Some(a) => TransitionProperty::One(a),
            None => TransitionProperty::Other(Arc::from(n)),
        },
    })
}

/// An easing function.
fn easing(i: &mut Input<'_, '_>) -> Result<Easing, Option<DeclError>> {
    match i.peek().ok_or(None)? {
        Tok::Ident(s) => {
            let e = Easing::named(&lowercase(s)).ok_or(None)?;
            i.next();
            Ok(e)
        }
        Tok::Function(f) => {
            let f = lowercase(f);
            i.next();
            let mut a = i.args().ok_or(None)?;
            let e = match f.as_ref() {
                "cubic-bezier" => {
                    let mut v = [0.0; 4];
                    for (k, slot) in v.iter_mut().enumerate() {
                        if k > 0 && !a.eat(Tok::Comma) {
                            return Err(None);
                        }
                        *slot = a.number().ok_or(None)?;
                    }
                    if !(0.0..=1.0).contains(&v[0]) || !(0.0..=1.0).contains(&v[2]) {
                        return Err(None);
                    }
                    Easing::CubicBezier(v)
                }
                "steps" => {
                    let n = a.number().ok_or(None)?;
                    if n < 1.0 || n.fract() != 0.0 {
                        return Err(None);
                    }
                    let position = if a.eat(Tok::Comma) {
                        match a.ident().map(lowercase).as_deref() {
                            Some("jump-start" | "start") => StepPosition::Start,
                            Some("jump-end" | "end") => StepPosition::End,
                            Some("jump-none") => StepPosition::None,
                            Some("jump-both") => StepPosition::Both,
                            _ => return Err(None),
                        }
                    } else {
                        StepPosition::End
                    };
                    if position == StepPosition::None && n < 2.0 {
                        return Err(None);
                    }
                    Easing::Steps(n as u32, position)
                }
                "linear" => {
                    return Err(Some(DeclError::UnsupportedValue {
                        reason: "linear() with stops isn't supported yet; use cubic-bezier() or steps()",
                    }));
                }
                _ => return Err(None),
            };
            if !a.at_end() {
                return Err(None);
            }
            Ok(e)
        }
        _ => Err(None),
    }
}

/// Whether `s` is a CSS-wide keyword, which isn't a name.
fn is_wide_keyword(s: &str) -> bool {
    matches!(
        lowercase(s).as_ref(),
        "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default"
    )
}

/// An `animation-name` entry: `None` for `none`. The CSS-wide keywords aren't names.
fn animation_name(i: &mut Input<'_, '_>) -> Option<Option<Arc<str>>> {
    match i.next()? {
        Tok::Str(s) => Some(Some(Arc::from(s))),
        Tok::Ident(s) => match lowercase(s).as_ref() {
            "none" => Some(None),
            "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default" => None,
            _ => Some(Some(Arc::from(s))),
        },
        _ => None,
    }
}

/// An `animation-iteration-count` entry: `infinite` or a number, not negative.
fn iteration_count(i: &mut Input<'_, '_>) -> Option<f32> {
    if i.eat_ident("infinite") {
        return Some(f32::INFINITY);
    }
    i.number().filter(|n| *n >= 0.0)
}

/// An `animation-play-state` entry: whether it's `paused`.
fn play_state(i: &mut Input<'_, '_>) -> Option<bool> {
    match lowercase(i.ident()?).as_ref() {
        "running" => Some(false),
        "paused" => Some(true),
        _ => None,
    }
}

/// The `animation` shorthand: per entry, a name, a duration, an easing, a delay, a count, a direction, a fill and
/// a play state, in any order, the first time the duration. A keyword is taken as a direction, fill or state
/// before it's taken as the name, as CSS has it.
fn animation_shorthand(i: &mut Input<'_, '_>) -> Result<Animations, Option<DeclError>> {
    type Entry = (Option<Arc<str>>, f32, Easing, f32, f32, Direction, Fill, bool);
    let entries: Arc<[Entry]> = comma_list_err(i, |i| {
        let (mut name, mut times, mut ease) = (None, Vec::new(), None);
        let (mut count, mut direction, mut fill, mut paused) = (None, None, None, None);
        while !i.at_end() {
            if let Some(t) = time(i) {
                if times.len() == 2 {
                    return Err(None);
                }
                times.push(t);
                continue;
            }
            if count.is_none()
                && let Some(n) = match i.peek() {
                    Some(Tok::Number(_)) => i.number(),
                    Some(Tok::Ident(s)) if s.eq_ignore_ascii_case("infinite") => iteration_count(i),
                    _ => None,
                }
            {
                if n < 0.0 {
                    return Err(None);
                }
                count = Some(n);
                continue;
            }
            let is_easing = match i.peek() {
                Some(Tok::Function(_)) => true,
                Some(Tok::Ident(s)) => Easing::named(&lowercase(s)).is_some(),
                _ => false,
            };
            if is_easing && ease.is_none() {
                ease = Some(easing(i)?);
                continue;
            }
            if let Some(Tok::Ident(s)) = i.peek() {
                let s = lowercase(s);
                if direction.is_none()
                    && let Some(d) = Direction::named(&s)
                {
                    i.next();
                    direction = Some(d);
                    continue;
                }
                if fill.is_none()
                    && s != "none"
                    && let Some(f) = Fill::named(&s)
                {
                    i.next();
                    fill = Some(f);
                    continue;
                }
                if paused.is_none() && matches!(s.as_ref(), "running" | "paused") {
                    paused = play_state(i);
                    continue;
                }
            }
            if name.is_some() {
                return Err(None);
            }
            name = Some(animation_name(i).ok_or(None)?);
        }
        let duration = times.first().copied().unwrap_or(0.0);
        if duration < 0.0 {
            return Err(None);
        }
        Ok((
            name.flatten(),
            duration,
            ease.unwrap_or(Easing::EASE),
            times.get(1).copied().unwrap_or(0.0),
            count.unwrap_or(1.0),
            direction.unwrap_or_default(),
            fill.unwrap_or_default(),
            paused.unwrap_or(false),
        ))
    })?;
    Ok(Animations {
        name: entries.iter().map(|e| e.0.clone()).collect(),
        duration: entries.iter().map(|e| e.1).collect(),
        easing: entries.iter().map(|e| e.2).collect(),
        delay: entries.iter().map(|e| e.3).collect(),
        iterations: entries.iter().map(|e| e.4).collect(),
        direction: entries.iter().map(|e| e.5).collect(),
        fill: entries.iter().map(|e| e.6).collect(),
        paused: entries.iter().map(|e| e.7).collect(),
    })
}

/// The `transition` shorthand: per entry, a property (or `none`, alone), a duration, an easing and a delay, in
/// any order, the first time the duration.
fn transition_shorthand(i: &mut Input<'_, '_>) -> Result<Transitions, Option<DeclError>> {
    let entries = comma_list_err(i, |i| {
        let (mut property, mut times, mut ease, mut behavior) = (None, Vec::new(), None, false);
        while !i.at_end() {
            if let Some(t) = time(i) {
                if times.len() == 2 {
                    return Err(None);
                }
                times.push(t);
                continue;
            }
            let is_easing = match i.peek() {
                Some(Tok::Function(_)) => true,
                Some(Tok::Ident(s)) => Easing::named(&lowercase(s)).is_some(),
                _ => false,
            };
            if is_easing && ease.is_none() {
                ease = Some(easing(i)?);
                continue;
            }
            let name = i.ident().ok_or(None)?;
            if !behavior && matches!(lowercase(name).as_ref(), "normal" | "allow-discrete") {
                behavior = true;
                continue;
            }
            if property.is_some() {
                return Err(None);
            }
            property = Some(if name.eq_ignore_ascii_case("none") {
                None
            } else {
                Some(transition_property(name).ok_or(None)?)
            });
        }
        let duration = times.first().copied().unwrap_or(0.0);
        if duration < 0.0 {
            return Err(None);
        }
        Ok((
            property.unwrap_or(Some(TransitionProperty::All)),
            duration,
            times.get(1).copied().unwrap_or(0.0),
            ease.unwrap_or(Easing::EASE),
        ))
    })?;
    // `none` only on its own.
    if entries.len() > 1 && entries.iter().any(|e| e.0.is_none()) {
        return Err(None);
    }
    Ok(Transitions {
        property: entries.iter().filter_map(|e| e.0.clone()).collect(),
        duration: entries.iter().map(|e| e.1).collect(),
        delay: entries.iter().map(|e| e.2).collect(),
        easing: entries.iter().map(|e| e.3).collect(),
    })
}

fn side(name: &str) -> usize {
    match name {
        "top" => 0,
        "right" => 1,
        "bottom" => 2,
        _ => 3,
    }
}

/// A `mask` value: `none`, `url(#id)` or one gradient.
fn mask(i: &mut Input<'_, '_>) -> Result<MaskValue, Option<DeclError>> {
    if i.eat_ident("none") {
        return Ok(MaskValue::None);
    }
    if let Some(url) = take_url(i) {
        let id = url?.strip_prefix('#').ok_or(Some(DeclError::UnsupportedValue {
            reason: "a mask's url() names an svg mask element by #id; images aren't loaded",
        }))?;
        return Ok(MaskValue::Url(id.into()));
    }
    let Some(Tok::Function(f)) = i.next() else {
        return Err(None);
    };
    let lower = lowercase(f);
    let mut a = i.args().ok_or(None)?;
    if !lower.ends_with("gradient") {
        return Err(None);
    }
    let g = gradient(f, &mut a).ok_or(None)?;
    if i.eat(Tok::Comma) {
        return Err(Some(DeclError::UnsupportedValue {
            reason: "Sprig masks with one layer",
        }));
    }
    Ok(MaskValue::Image(Arc::new(g)))
}

/// A `url()`, unquoted or quoted, if one is next: the address it names, or `Err` when it's malformed.
fn take_url<'a>(i: &mut Input<'_, 'a>) -> Option<Result<&'a str, Option<DeclError>>> {
    match i.peek()? {
        Tok::Url(s) => {
            i.next();
            Some(Ok(s))
        }
        Tok::Function(f) if f.eq_ignore_ascii_case("url") => {
            i.next();
            let Some(mut a) = i.args() else {
                return Some(Err(None));
            };
            Some(match a.next() {
                Some(Tok::Str(s)) if a.at_end() => Ok(s),
                _ => Err(None),
            })
        }
        _ => None,
    }
}

/// A `clip-path` value.
fn clip_path(i: &mut Input<'_, '_>) -> Option<ClipPathValue> {
    if i.eat_ident("none") {
        return Some(ClipPathValue::None);
    }
    if let Some(url) = take_url(i) {
        return Some(ClipPathValue::Url(url.ok()?.strip_prefix('#')?.into()));
    }
    let Some(Tok::Function(f)) = i.next() else {
        return None;
    };
    let mut a = i.args()?;
    let shape = match lowercase(f).as_str() {
        "inset" => {
            let lengths = |a: &mut Input<'_, '_>| {
                let mut v = Vec::with_capacity(4);
                while v.len() < 4
                    && let Some(l) = a.length()
                {
                    v.push(l);
                }
                Some(match v[..] {
                    [a] => [a, a, a, a],
                    [a, b] => [a, b, a, b],
                    [a, b, c] => [a, b, c, b],
                    [a, b, c, d] => [a, b, c, d],
                    _ => return None,
                })
            };
            let insets = lengths(&mut a)?;
            let radii = if a.eat_ident("round") {
                lengths(&mut a)?
            } else {
                [Length::ZERO; 4]
            };
            BasicShape::Inset { insets, radii }
        }
        "circle" => BasicShape::Circle {
            radius: shape_radius(&mut a).unwrap_or(ShapeRadius::ClosestSide),
            at: at_position(&mut a)?,
        },
        "ellipse" => {
            let (rx, ry) = match shape_radius(&mut a) {
                Some(rx) => (rx, shape_radius(&mut a)?),
                None => (ShapeRadius::ClosestSide, ShapeRadius::ClosestSide),
            };
            BasicShape::Ellipse {
                rx,
                ry,
                at: at_position(&mut a)?,
            }
        }
        "polygon" => {
            let rule = shape_rule(&mut a)?;
            let mut points = Vec::new();
            loop {
                points.push((a.length()?, a.length()?));
                if !a.eat(Tok::Comma) {
                    break;
                }
            }
            BasicShape::Polygon {
                rule,
                points: points.into(),
            }
        }
        "path" => {
            let rule = shape_rule(&mut a)?;
            let Some(Tok::Str(d)) = a.next() else {
                return None;
            };
            BasicShape::Path { rule, d: d.into() }
        }
        _ => return None,
    };
    a.at_end().then(|| ClipPathValue::Shape(Arc::new(shape)))
}

/// A basic shape's radius, if one is next.
fn shape_radius(i: &mut Input<'_, '_>) -> Option<ShapeRadius> {
    if i.eat_ident("closest-side") {
        return Some(ShapeRadius::ClosestSide);
    }
    if i.eat_ident("farthest-side") {
        return Some(ShapeRadius::FarthestSide);
    }
    if matches!(i.peek(), Some(Tok::Dimension(v, _) | Tok::Percentage(v) | Tok::Number(v)) if v < 0.0) {
        return None;
    }
    i.length().map(ShapeRadius::Length)
}

/// A basic shape's `at <position>`, centered without one; `None` when what follows `at` isn't a position.
fn at_position(i: &mut Input<'_, '_>) -> Option<(Length, Length)> {
    if !i.eat_ident("at") {
        return Some((Length::Percent(50.0), Length::Percent(50.0)));
    }
    position(i)
}

/// A `<position>` of one or two values, if one is next (nothing is consumed when it isn't): each a length or a
/// keyword, which says which axis it's on; lengths and `center` fill x first, then y, and a side left out is
/// centered.
fn position(i: &mut Input<'_, '_>) -> Option<(Length, Length)> {
    let mut t = i.clone();
    let mut x = None;
    let mut y = None;
    let mut either = Vec::new();
    for _ in 0..2 {
        if let Some(l) = t.length() {
            either.push(l);
            continue;
        }
        let Some(Tok::Ident(k)) = t.peek() else { break };
        let v = match lowercase(k).as_str() {
            "left" => (Some(0.0), None),
            "right" => (Some(100.0), None),
            "top" => (None, Some(0.0)),
            "bottom" => (None, Some(100.0)),
            "center" => (None, None),
            _ => break,
        };
        t.next();
        let taken = match v {
            (Some(p), _) => x.replace(Length::Percent(p)).is_some(),
            (_, Some(p)) => y.replace(Length::Percent(p)).is_some(),
            _ => {
                either.push(Length::Percent(50.0));
                false
            }
        };
        if taken {
            return None;
        }
    }
    if x.is_none() && y.is_none() && either.is_empty() {
        return None;
    }
    for l in either {
        if x.is_none() {
            x = Some(l);
        } else if y.is_none() {
            y = Some(l);
        } else {
            return None;
        }
    }
    *i = t;
    let center = Length::Percent(50.0);
    Some((x.unwrap_or(center), y.unwrap_or(center)))
}

/// Why a three or four value position is refused.
const EDGE_OFFSETS: &str = "positions from an edge (`right 10px bottom 5px`) aren't supported; use \
                            `calc(100% - 10px) calc(100% - 5px)`";

/// Whether a position's third value is next: a length or a position keyword.
fn edge_offsets(i: &mut Input<'_, '_>) -> bool {
    let mut t = i.clone();
    t.length().is_some()
        || ["left", "right", "top", "bottom", "center"]
            .iter()
            .any(|k| t.eat_ident(k))
}

/// One background layer's `background-size`, if one is next.
fn bg_size(i: &mut Input<'_, '_>) -> Option<BgSize> {
    if i.eat_ident("cover") {
        return Some(BgSize::Cover);
    }
    if i.eat_ident("contain") {
        return Some(BgSize::Contain);
    }
    // A side: `Some(None)` for auto, `None` when neither is next.
    fn side(i: &mut Input<'_, '_>) -> Option<Option<Length>> {
        if i.eat_ident("auto") {
            return Some(None);
        }
        if matches!(i.peek(), Some(Tok::Dimension(v, _) | Tok::Percentage(v) | Tok::Number(v)) if v < 0.0) {
            return None;
        }
        i.length().map(Some)
    }
    let w = side(i)?;
    Some(BgSize::Size(w, side(i).flatten()))
}

/// Why `background-repeat: space` is refused.
const SPACE: &str = "`space` would need gaps between tiles; use `repeat` or `round`";

/// One background layer's `background-repeat`, x then y, if one is next; `space` is refused with a reason.
fn bg_repeat(i: &mut Input<'_, '_>) -> Result<Option<[BgRepeat; 2]>, Option<DeclError>> {
    if i.eat_ident("repeat-x") {
        return Ok(Some([BgRepeat::Repeat, BgRepeat::NoRepeat]));
    }
    if i.eat_ident("repeat-y") {
        return Ok(Some([BgRepeat::NoRepeat, BgRepeat::Repeat]));
    }
    fn one(i: &mut Input<'_, '_>) -> Result<Option<BgRepeat>, Option<DeclError>> {
        let Some(Tok::Ident(s)) = i.peek() else {
            return Ok(None);
        };
        let r = match lowercase(s).as_str() {
            "repeat" => BgRepeat::Repeat,
            "no-repeat" => BgRepeat::NoRepeat,
            "round" => BgRepeat::Round,
            "space" => return Err(Some(DeclError::UnsupportedValue { reason: SPACE })),
            _ => return Ok(None),
        };
        i.next();
        Ok(Some(r))
    }
    let Some(x) = one(i)? else {
        return Ok(None);
    };
    Ok(Some([x, one(i)?.unwrap_or(x)]))
}

/// A list of background layers' values, `None` when every one is the initial value.
fn layer_list<T: PartialEq>(list: Vec<T>, initial: T) -> Option<Arc<[T]>> {
    list.iter().any(|v| *v != initial).then(|| list.into())
}

/// A polygon's or path's leading `nonzero,` or `evenodd,`.
fn shape_rule(i: &mut Input<'_, '_>) -> Option<FillRule> {
    let rule = if i.eat_ident("evenodd") {
        FillRule::EvenOdd
    } else if i.eat_ident("nonzero") {
        FillRule::NonZero
    } else {
        return Some(FillRule::NonZero);
    };
    i.eat(Tok::Comma).then_some(rule)
}

/// One to four values expanded to top, right, bottom, left.
fn four<'t, 'a, T: Copy>(
    i: &mut Input<'t, 'a>,
    mut one: impl FnMut(&mut Input<'t, 'a>) -> Option<T>,
) -> Result<[T; 4], Option<DeclError>> {
    let mut v = Vec::with_capacity(4);
    while v.len() < 4 && !i.at_end() {
        v.push(one(i).ok_or(None)?);
    }
    Ok(match v[..] {
        [a] => [a, a, a, a],
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        [a, b, c, d] => [a, b, c, d],
        _ => return Err(None),
    })
}

/// A length in SVG's user units: a CSS length, or a bare number of pixels.
fn user_length(i: &mut Input<'_, '_>) -> Option<Length> {
    match i.peek()? {
        Tok::Number(v) => {
            i.next();
            Some(Length::Px(v))
        }
        _ => i.length(),
    }
}

/// A length that can't be negative. A negative one doesn't parse, but a math function's is clamped to 0, as CSS
/// has it (when it's known only at layout, by `max(0, ...)`).
fn non_negative(i: &mut Input<'_, '_>) -> Option<Length> {
    let math = i.at_math();
    let l = i.length()?;
    let v = match l {
        Length::Calc(c) => return c.at_least_zero(),
        Length::Px(v)
        | Length::Percent(v)
        | Length::Em(v)
        | Length::Rem(v)
        | Length::Vw(v)
        | Length::Vh(v)
        | Length::Vmin(v)
        | Length::Vmax(v)
        | Length::Lh(v)
        | Length::Rlh(v) => v,
    };
    match v >= 0.0 {
        true => Some(l),
        false => math.then_some(Length::ZERO),
    }
}

fn overflow(i: &mut Input<'_, '_>) -> Result<Overflow, Option<DeclError>> {
    match i.ident().map(lowercase).as_deref() {
        Some("visible") => Ok(Overflow::Visible),
        Some("hidden" | "clip") => Ok(Overflow::Hidden),
        Some("scroll" | "auto") => Ok(Overflow::Scroll),
        _ => Err(None),
    }
}

fn flex_direction(i: &mut Input<'_, '_>) -> Result<FlexDirection, Option<DeclError>> {
    match i.ident().map(lowercase).as_deref() {
        Some("row") => Ok(FlexDirection::Row),
        Some("row-reverse") => Ok(FlexDirection::RowReverse),
        Some("column") => Ok(FlexDirection::Column),
        Some("column-reverse") => Ok(FlexDirection::ColumnReverse),
        _ => Err(None),
    }
}

/// `nowrap`, or `wrap` or `wrap-reverse` and `balance` in either order (each at most once, at least one of them).
fn flex_wrap(i: &mut Input<'_, '_>) -> Result<FlexWrap, Option<DeclError>> {
    let (mut wrap, mut balance) = (None, false);
    while let Some(Tok::Ident(s)) = i.peek() {
        match lowercase(s).as_ref() {
            "nowrap" if wrap.is_none() && !balance => {
                i.next();
                return Ok(FlexWrap::NoWrap);
            }
            "wrap" if wrap.is_none() => wrap = Some(FlexWrap::Wrap),
            "wrap-reverse" if wrap.is_none() => wrap = Some(FlexWrap::WrapReverse),
            "balance" if !balance => balance = true,
            _ => break,
        }
        i.next();
    }
    match (wrap, balance) {
        (Some(FlexWrap::WrapReverse), true) => Ok(FlexWrap::BalanceReverse),
        (_, true) => Ok(FlexWrap::Balance),
        (Some(w), false) => Ok(w),
        (None, false) => Err(None),
    }
}

/// A `safe` or `unsafe` before a positional alignment, consumed, if one is next.
fn align_safety(i: &mut Input<'_, '_>) -> AlignSafety {
    if i.eat_ident("safe") {
        AlignSafety::Safe
    } else if i.eat_ident("unsafe") {
        AlignSafety::Unsafe
    } else {
        AlignSafety::Default
    }
}

fn content_align(i: &mut Input<'_, '_>) -> Result<Option<Aligned<ContentAlign>>, Option<DeclError>> {
    let safety = align_safety(i);
    let positional = |keyword| Ok(Some(Aligned { keyword, safety }));
    let distributed = |keyword| match safety {
        AlignSafety::Default => Ok(Some(Aligned { keyword, safety })),
        _ => Err(None),
    };
    match i.ident().map(lowercase).as_deref() {
        Some("normal") if safety == AlignSafety::Default => Ok(None),
        Some("start" | "left") => positional(ContentAlign::Start),
        Some("end" | "right") => positional(ContentAlign::End),
        Some("flex-start") => positional(ContentAlign::FlexStart),
        Some("flex-end") => positional(ContentAlign::FlexEnd),
        Some("center") => positional(ContentAlign::Center),
        Some("stretch") => distributed(ContentAlign::Stretch),
        Some("space-between") => distributed(ContentAlign::SpaceBetween),
        Some("space-around") => distributed(ContentAlign::SpaceAround),
        Some("space-evenly") => distributed(ContentAlign::SpaceEvenly),
        _ => Err(None),
    }
}

/// A flex basis: a size, or `content`.
fn flex_basis(i: &mut Input<'_, '_>) -> Option<Size> {
    if i.eat_ident("content") {
        return Some(Size::Content);
    }
    i.size(false)
}

fn item_align(i: &mut Input<'_, '_>) -> Result<Option<Aligned<ItemAlign>>, Option<DeclError>> {
    let safety = align_safety(i);
    let positional = |keyword| Ok(Some(Aligned { keyword, safety }));
    let plain = |keyword| match safety {
        AlignSafety::Default => Ok(Some(Aligned { keyword, safety })),
        _ => Err(None),
    };
    match i.ident().map(lowercase).as_deref() {
        Some("normal") if safety == AlignSafety::Default => Ok(None),
        Some("start" | "left") => positional(ItemAlign::Start),
        Some("end" | "right") => positional(ItemAlign::End),
        Some("self-start") => positional(ItemAlign::SelfStart),
        Some("self-end") => positional(ItemAlign::SelfEnd),
        Some("flex-start") => positional(ItemAlign::FlexStart),
        Some("flex-end") => positional(ItemAlign::FlexEnd),
        Some("center") => positional(ItemAlign::Center),
        Some("baseline") => plain(ItemAlign::Baseline),
        Some("stretch") => plain(ItemAlign::Stretch),
        _ => Err(None),
    }
}

/// A border style keyword, consumed, if one is next.
fn border_style_opt(i: &mut Input<'_, '_>) -> Result<Option<BorderStyle>, Option<DeclError>> {
    let Some(Tok::Ident(s)) = i.peek() else { return Ok(None) };
    let v = match lowercase(s).as_str() {
        "none" | "hidden" => BorderStyle::None,
        "solid" => BorderStyle::Solid,
        "dashed" => BorderStyle::Dashed,
        "double" => BorderStyle::Double,
        "groove" => BorderStyle::Groove,
        "ridge" => BorderStyle::Ridge,
        "inset" => BorderStyle::Inset,
        "outset" => BorderStyle::Outset,
        "dotted" => BorderStyle::Dotted,
        _ => return Ok(None),
    };
    i.next();
    Ok(Some(v))
}

/// An outline's style, if next: a border style, or `auto`, which Sprig draws solid.
fn outline_style_opt(i: &mut Input<'_, '_>) -> Result<Option<BorderStyle>, Option<DeclError>> {
    if i.eat_ident("auto") {
        return Ok(Some(BorderStyle::Solid));
    }
    if i.eat_ident("hidden") {
        return Err(None);
    }
    border_style_opt(i)
}

/// An outline's color, if next: a color, or `auto`, the current color.
fn outline_color_opt(i: &mut Input<'_, '_>) -> Result<Option<ColorValue>, Option<DeclError>> {
    if i.eat_ident("auto") {
        return Ok(Some(ColorValue::CurrentColor));
    }
    if let Some(Tok::Ident(v)) = i.peek()
        && lowercase(v) == "invert"
    {
        return Err(Some(DeclError::UnsupportedValue {
            reason: "Sprig doesn't invert what's behind an outline; name a color",
        }));
    }
    Ok(i.color())
}

/// `none`, or any of `underline`, `overline` and `line-through` once each, if next.
fn decoration_lines_opt(i: &mut Input<'_, '_>) -> Result<Option<DecorationLines>, Option<DeclError>> {
    if i.eat_ident("none") {
        return Ok(Some(DecorationLines::default()));
    }
    let mut lines = DecorationLines::default();
    let mut any = false;
    while let Some(Tok::Ident(s)) = i.peek() {
        let slot = match lowercase(s).as_str() {
            "underline" => &mut lines.underline,
            "overline" => &mut lines.overline,
            "line-through" => &mut lines.line_through,
            "blink" => {
                return Err(Some(DeclError::UnsupportedValue {
                    reason: "Sprig doesn't blink text",
                }));
            }
            _ => break,
        };
        if std::mem::replace(slot, true) {
            return Err(None);
        }
        any = true;
        i.next();
    }
    Ok(any.then_some(lines))
}

/// A `touch-action` value.
fn touch_action(i: &mut Input<'_, '_>) -> Result<TouchAction, Option<DeclError>> {
    if i.eat_ident("auto") {
        return Ok(TouchAction::AUTO);
    }
    if i.eat_ident("manipulation") {
        return Ok(TouchAction::AUTO);
    }
    if i.eat_ident("none") {
        return Ok(TouchAction::NONE);
    }
    let mut t = TouchAction::NONE;
    let mut any = false;
    while let Some(Tok::Ident(s)) = i.peek() {
        let slot = match lowercase(s).as_str() {
            "pan-x" => &mut t.pan_x,
            "pan-y" => &mut t.pan_y,
            "pinch-zoom" => &mut t.pinch_zoom,
            "pan-left" | "pan-right" | "pan-up" | "pan-down" => {
                return Err(Some(DeclError::UnsupportedValue {
                    reason: "Sprig lets a touch pan both ways along an axis or neither; use `pan-x` or `pan-y`",
                }));
            }
            _ => break,
        };
        if std::mem::replace(slot, true) {
            return Err(None);
        }
        any = true;
        i.next();
    }
    if any { Ok(t) } else { Err(None) }
}

/// A decoration style, consumed, if one is next.
fn decoration_style_opt(i: &mut Input<'_, '_>) -> Option<DecorationStyle> {
    let Some(Tok::Ident(s)) = i.peek() else {
        return None;
    };
    let style = match lowercase(s).as_str() {
        "solid" => DecorationStyle::Solid,
        "double" => DecorationStyle::Double,
        "dotted" => DecorationStyle::Dotted,
        "dashed" => DecorationStyle::Dashed,
        "wavy" => DecorationStyle::Wavy,
        _ => return None,
    };
    i.next();
    Some(style)
}

/// Whether a declaration resolves before the others: font size (other lengths' `em` depends on it) and custom
/// properties.
pub fn is_early(d: &Decl) -> bool {
    matches!(d, Decl::FontSize(_) | Decl::Custom(..))
}

/// Whether a declaration's computed value depends on the viewport's size: a font size or line height in a
/// viewport unit (other lengths stay relative until layout).
pub fn uses_viewport(d: &Decl) -> bool {
    match d {
        Decl::FontSize(FontSizeValue::Length(l))
        | Decl::LineHeight(LineHeightValue::Length(l))
        | Decl::LetterSpacing(l) => l.uses_viewport(),
        Decl::TextShadow(v) => v.iter().any(|s| [s.x, s.y, s.blur].iter().any(|l| l.uses_viewport())),
        _ => false,
    }
}

/// Applies a declaration to `s`, whose parent's computed style is `parent`.
/// The style's animations, to set one of: made (from the initial ones) if it has none, and its own.
fn animations(s: &mut ComputedStyle) -> &mut Animations {
    Arc::make_mut(s.animations.get_or_insert_with(|| Arc::new(Animations::initial())))
}

/// The style's transitions, to set one of: made (from the initial ones) if it has none, and its own.
fn transitions(s: &mut ComputedStyle) -> &mut Transitions {
    Arc::make_mut(s.transitions.get_or_insert_with(|| Arc::new(Transitions::initial())))
}

pub fn apply(s: &mut ComputedStyle, d: &Decl, parent: &ComputedStyle, root: Root, viewport: (f32, f32)) {
    match d {
        Decl::Display(v) => s.display = *v,
        Decl::Position(v) => s.position = *v,
        Decl::ZIndex(v) => s.z_index = *v,
        Decl::Inset(i, v) => s.inset[*i] = *v,
        Decl::Width(v) => s.width = *v,
        Decl::Height(v) => s.height = *v,
        Decl::MinWidth(v) => s.min_width = *v,
        Decl::MinHeight(v) => s.min_height = *v,
        Decl::MaxWidth(v) => s.max_width = *v,
        Decl::MaxHeight(v) => s.max_height = *v,
        Decl::AspectRatio(v) => s.aspect_ratio = *v,
        Decl::BoxSizing(v) => s.box_sizing = *v,
        Decl::Float(v) => s.float = *v,
        Decl::Clear(v) => s.clear = *v,
        Decl::Contain(v) => s.contain = *v,
        Decl::OverflowX(v) => s.overflow_x = *v,
        Decl::OverflowY(v) => s.overflow_y = *v,
        Decl::Margin(i, v) => s.margin[*i] = *v,
        Decl::Padding(i, v) => s.padding[*i] = *v,
        Decl::RowGap(v) => s.row_gap = *v,
        Decl::ColumnGap(v) => s.column_gap = *v,
        Decl::FlexDirection(v) => s.flex_direction = *v,
        Decl::FlexWrap(v) => s.flex_wrap = *v,
        Decl::FlexLineCount(v) => s.flex_line_count = *v,
        Decl::FlexGrow(v) => s.flex_grow = *v,
        Decl::FlexShrink(v) => s.flex_shrink = *v,
        Decl::FlexBasis(v) => s.flex_basis = *v,
        Decl::JustifyContent(v) => s.justify_content = *v,
        Decl::AlignContent(v) => s.align_content = *v,
        Decl::AlignItems(v) => s.align_items = *v,
        Decl::AlignSelf(v) => s.align_self = *v,
        Decl::JustifyItems(v) => s.justify_items = *v,
        Decl::JustifySelf(v) => s.justify_self = *v,
        Decl::GridTemplateColumns(v) => s.grid_template_columns = v.clone(),
        Decl::GridTemplateRows(v) => s.grid_template_rows = v.clone(),
        Decl::GridAutoColumns(v) => s.grid_auto_columns = v.clone(),
        Decl::GridAutoRows(v) => s.grid_auto_rows = v.clone(),
        Decl::GridTemplateAreas(v) => s.grid_template_areas = v.clone(),
        Decl::GridColumnStart(v) => s.grid_column.0 = v.clone(),
        Decl::GridColumnEnd(v) => s.grid_column.1 = v.clone(),
        Decl::GridRowStart(v) => s.grid_row.0 = v.clone(),
        Decl::GridRowEnd(v) => s.grid_row.1 = v.clone(),
        Decl::GridAutoFlow(v) => s.grid_auto_flow = *v,
        Decl::BackgroundColor(v) => s.background_color = *v,
        Decl::BackgroundImage(v) => s.background_image = v.clone(),
        Decl::BackgroundPosition(v) => s.background_position = v.clone(),
        Decl::BackgroundSize(v) => s.background_size = v.clone(),
        Decl::BackgroundRepeat(v) => s.background_repeat = v.clone(),
        Decl::BorderWidth(i, v) => s.border_width[*i] = *v,
        Decl::BorderStyle(i, v) => s.border_style[*i] = *v,
        Decl::BorderColor(i, v) => s.border_color[*i] = *v,
        Decl::OutlineWidth(v) => s.outline_width = *v,
        Decl::OutlineStyle(v) => s.outline_style = *v,
        Decl::OutlineColor(v) => s.outline_color = *v,
        Decl::OutlineOffset(v) => s.outline_offset = *v,
        Decl::BorderRadius(i, v) => s.border_radius[*i] = *v,
        Decl::BoxShadow(v) => s.box_shadow = v.clone(),
        Decl::TextShadow(v) => {
            // Lengths in pixels here, so text that inherits the shadow keeps its size.
            let ctx = s.length_ctx(root, viewport);
            let px = |l: Length| Length::Px(l.resolve(s.font_size, &ctx));
            s.text_shadow = if v
                .iter()
                .all(|sh| [sh.x, sh.y, sh.blur].iter().all(|l| matches!(l, Length::Px(_))))
            {
                v.clone()
            } else {
                v.iter()
                    .map(|sh| Shadow {
                        x: px(sh.x),
                        y: px(sh.y),
                        blur: px(sh.blur),
                        ..*sh
                    })
                    .collect()
            };
        }
        Decl::Opacity(v) => s.opacity = *v,
        Decl::Isolation(v) => s.isolation = *v,
        Decl::Effect(v) => s.effect = v.clone(),
        Decl::TransitionProperty(v) => transitions(s).property = v.clone(),
        Decl::TransitionDuration(v) => transitions(s).duration = v.clone(),
        Decl::TransitionDelay(v) => transitions(s).delay = v.clone(),
        Decl::TransitionTimingFunction(v) => transitions(s).easing = v.clone(),
        Decl::AnimationName(v) => animations(s).name = v.clone(),
        Decl::AnimationDuration(v) => animations(s).duration = v.clone(),
        Decl::AnimationTimingFunction(v) => animations(s).easing = v.clone(),
        Decl::AnimationDelay(v) => animations(s).delay = v.clone(),
        Decl::AnimationIterationCount(v) => animations(s).iterations = v.clone(),
        Decl::AnimationDirection(v) => animations(s).direction = v.clone(),
        Decl::AnimationFillMode(v) => animations(s).fill = v.clone(),
        Decl::AnimationPlayState(v) => animations(s).paused = v.clone(),
        Decl::Transform(v) => s.transform = v.clone(),
        Decl::TransformOrigin(x, y) => s.transform_origin = (*x, *y),
        Decl::Color(v) => {
            s.color = v.resolve(parent.color);
            s.color_set = matches!(v, ColorValue::Color(_));
        }
        Decl::FontFamily(v) => s.font_family = v.clone(),
        Decl::FontSize(v) => {
            let base = parent.font_size;
            s.font_size = match *v {
                FontSizeValue::Px(px) => px,
                FontSizeValue::Smaller => base / 1.2,
                FontSizeValue::Larger => base * 1.2,
                FontSizeValue::Length(l) => {
                    // `em`, `lh` and percentages are of the parent's font size and line height here.
                    let ctx = LengthCtx {
                        font_size: base,
                        line_height: parent.lh(),
                        root_font_size: root.font_size,
                        root_line_height: root.line_height,
                        viewport,
                    };
                    l.resolve(base, &ctx)
                }
            }
        }
        Decl::FontWeight(v) => {
            let w = parent.font_weight;
            s.font_weight = match *v {
                FontWeightValue::Absolute(n) => n,
                FontWeightValue::Bolder if w < 350 => 400,
                FontWeightValue::Bolder if w < 550 => 700,
                FontWeightValue::Bolder => 900,
                FontWeightValue::Lighter if w < 550 => 100,
                FontWeightValue::Lighter if w < 750 => 400,
                FontWeightValue::Lighter => 700,
            }
        }
        Decl::FontStyle(v) => s.font_style = *v,
        Decl::LineHeight(v) => {
            s.line_height = match *v {
                LineHeightValue::Normal => LineHeight::Normal,
                LineHeightValue::Number(n) => LineHeight::Number(n),
                LineHeightValue::Length(l) => {
                    // Percentages are of the font size, and `lh` of the parent's line height.
                    let ctx = LengthCtx {
                        line_height: parent.lh(),
                        ..s.length_ctx(root, viewport)
                    };
                    LineHeight::Px(l.resolve(s.font_size, &ctx))
                }
            }
        }
        Decl::TextAlign(v) => s.text_align = *v,
        Decl::Direction(v) => s.direction = *v,
        Decl::WhiteSpace(v) => s.white_space = *v,
        Decl::TextOverflow(v) => s.text_overflow = *v,
        Decl::TextTransform(v) => s.text_transform = *v,
        // Computed to pixels where it's declared, so descendants with another font size inherit those pixels;
        // a percentage is of the font size, as CSS Text 4 has it.
        Decl::LetterSpacing(l) => s.letter_spacing = l.resolve(s.font_size, &s.length_ctx(root, viewport)),
        Decl::TextDecorationLine(v) => s.text_decoration_line = *v,
        Decl::TextDecorationColor(v) => s.text_decoration_color = *v,
        Decl::TextDecorationStyle(v) => s.text_decoration_style = *v,
        Decl::Visibility(v) => s.visibility = *v,
        Decl::ObjectFit(v) => s.object_fit = *v,
        Decl::ObjectPosition(v) => s.object_position = *v,
        Decl::ImageRendering(v) => s.image_rendering = *v,
        Decl::Cursor(v) => s.cursor = v.clone(),
        Decl::PointerEvents(v) => s.pointer_events = *v,
        Decl::UserSelect(v) => {
            if let Some(v) = v {
                s.user_select = *v;
            }
        }
        Decl::TouchAction(v) => s.touch_action = *v,
        Decl::ScrollbarWidth(v) => s.scrollbar_width = *v,
        Decl::ScrollbarColor(v) => s.scrollbar_color = *v,
        Decl::Fill(v) => Arc::make_mut(&mut s.svg).fill = v.clone(),
        Decl::FillRule(v) => Arc::make_mut(&mut s.svg).fill_rule = *v,
        Decl::FillOpacity(v) => Arc::make_mut(&mut s.svg).fill_opacity = *v,
        Decl::Stroke(v) => Arc::make_mut(&mut s.svg).stroke = v.clone(),
        Decl::StopColor(v) => Arc::make_mut(&mut s.svg).stop_color = *v,
        Decl::StopOpacity(v) => Arc::make_mut(&mut s.svg).stop_opacity = *v,
        Decl::ClipRule(v) => Arc::make_mut(&mut s.svg).clip_rule = *v,
        Decl::ClipPath(v) => s.clip_path = v.clone(),
        Decl::Mask(v) => s.mask = v.clone(),
        Decl::MaskType(v) => s.mask_type = *v,
        Decl::StrokeWidth(v) => Arc::make_mut(&mut s.svg).stroke_width = *v,
        Decl::StrokeLinecap(v) => Arc::make_mut(&mut s.svg).stroke_linecap = *v,
        Decl::TextAnchor(v) => Arc::make_mut(&mut s.svg).text_anchor = *v,
        Decl::DominantBaseline(v) => Arc::make_mut(&mut s.svg).dominant_baseline = *v,
        Decl::StrokeLinejoin(v) => Arc::make_mut(&mut s.svg).stroke_linejoin = *v,
        Decl::StrokeMiterlimit(v) => Arc::make_mut(&mut s.svg).stroke_miterlimit = *v,
        Decl::StrokeDasharray(v) => Arc::make_mut(&mut s.svg).stroke_dasharray = v.clone(),
        Decl::StrokeDashoffset(v) => Arc::make_mut(&mut s.svg).stroke_dashoffset = *v,
        Decl::StrokeOpacity(v) => Arc::make_mut(&mut s.svg).stroke_opacity = *v,
        Decl::Custom(..) | Decl::Pending { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::tokenize;

    fn parse_str(name: &str, value: &str) -> Result<Vec<Decl>, DeclError> {
        parse(name, &tokenize(value))
    }

    #[test]
    fn table_names_are_unique_and_lowercase() {
        let mut names: Vec<_> = PROPERTIES.iter().map(|p| p.name).collect();
        assert!(
            names
                .iter()
                .all(|n| n.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'))
        );
        names.sort();
        let n = names.len();
        names.dedup();
        assert_eq!(n, names.len());
    }

    #[test]
    fn every_supported_property_parses_something() {
        let samples: &[(&str, &str)] = &[
            ("inset", "0"),
            ("animation-play-state", "paused"),
            ("aspect-ratio", "16 / 9"),
            ("flex-flow", "column wrap"),
            ("grid-auto-flow", "row dense"),
            ("border-style", "solid"),
            ("border-color", "red"),
            ("border-width", "1px"),
            ("font-family", "\"Inter\", sans-serif"),
            ("cursor", "pointer"),
            ("touch-action", "pan-y pinch-zoom"),
            ("scrollbar-width", "thin"),
            ("scrollbar-color", "#888 transparent"),
            ("background", "red"),
            ("box-shadow", "none"),
            ("position", "absolute"),
            ("box-sizing", "border-box"),
            ("overflow", "hidden"),
            ("overflow-x", "hidden"),
            ("overflow-y", "hidden"),
            ("flex-direction", "column"),
            ("flex-wrap", "wrap"),
            ("font-style", "italic"),
            ("white-space", "nowrap"),
            ("visibility", "hidden"),
            ("object-fit", "cover"),
            ("object-position", "right 20%"),
            ("image-rendering", "pixelated"),
            ("fill-rule", "evenodd"),
            ("clip-rule", "evenodd"),
            ("clip-path", "circle(50%)"),
            ("mask-type", "alpha"),
            ("stroke-linecap", "round"),
            ("text-anchor", "middle"),
            ("dominant-baseline", "central"),
            ("stroke-linejoin", "bevel"),
            ("transform", "rotate(45deg)"),
            ("transform-origin", "left top"),
            ("text-overflow", "ellipsis"),
            ("background-repeat", "no-repeat"),
        ];
        for p in PROPERTIES.iter().filter(|p| p.status == Status::Supported) {
            let value = samples.iter().find(|(n, _)| *n == p.name).map(|(_, v)| *v);
            let candidates: Vec<&str> = match value {
                Some(v) => vec![v],
                None => vec![
                    "0",
                    "1",
                    "auto",
                    "red",
                    "none",
                    "normal",
                    "1 / 3",
                    "solid",
                    "1px solid red",
                    "center",
                    "1s",
                    "ease",
                    "ltr",
                ],
            };
            assert!(
                candidates.iter().any(|v| parse_str(p.name, v).is_ok()),
                "{} accepts none of {candidates:?}",
                p.name
            );
        }
    }

    #[test]
    fn flex_wrap_balance_parses() {
        let wrap = |v: &str| parse_str("flex-wrap", v);
        assert_eq!(wrap("balance").unwrap(), [Decl::FlexWrap(FlexWrap::Balance)]);
        assert_eq!(wrap("wrap balance").unwrap(), [Decl::FlexWrap(FlexWrap::Balance)]);
        assert_eq!(
            wrap("balance wrap-reverse").unwrap(),
            [Decl::FlexWrap(FlexWrap::BalanceReverse)]
        );
        assert_eq!(wrap("wrap-reverse").unwrap(), [Decl::FlexWrap(FlexWrap::WrapReverse)]);
        assert_eq!(wrap("nowrap").unwrap(), [Decl::FlexWrap(FlexWrap::NoWrap)]);
        for bad in ["nowrap balance", "balance balance", "wrap wrap-reverse", "no-wrap"] {
            assert!(wrap(bad).is_err(), "{bad}");
        }
        assert_eq!(
            parse_str("flex-flow", "column balance").unwrap(),
            [
                Decl::FlexDirection(FlexDirection::Column),
                Decl::FlexWrap(FlexWrap::Balance)
            ]
        );
        assert_eq!(parse_str("flex-line-count", "3").unwrap(), [Decl::FlexLineCount(3)]);
        for bad in ["0", "1.5", "-2", "auto"] {
            assert!(parse_str("flex-line-count", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn letter_spacing_parses() {
        assert_eq!(
            parse_str("letter-spacing", "normal").unwrap(),
            [Decl::LetterSpacing(Length::ZERO)]
        );
        assert_eq!(
            parse_str("letter-spacing", "-0.5px").unwrap(),
            [Decl::LetterSpacing(Length::Px(-0.5))]
        );
        assert_eq!(
            parse_str("letter-spacing", "0.1em").unwrap(),
            [Decl::LetterSpacing(Length::Em(0.1))]
        );
        assert!(matches!(
            parse_str("letter-spacing", "wide"),
            Err(DeclError::Invalid { .. })
        ));
    }

    #[test]
    fn alignment_safety_parses() {
        fn a<T>(keyword: T, safety: AlignSafety) -> Option<Aligned<T>> {
            Some(Aligned { keyword, safety })
        }
        assert_eq!(
            parse_str("justify-content", "safe end").unwrap(),
            [Decl::JustifyContent(a(ContentAlign::End, AlignSafety::Safe))]
        );
        assert_eq!(
            parse_str("align-items", "unsafe center").unwrap(),
            [Decl::AlignItems(a(ItemAlign::Center, AlignSafety::Unsafe))]
        );
        assert_eq!(
            parse_str("justify-self", "SAFE self-end").unwrap(),
            [Decl::JustifySelf(a(ItemAlign::SelfEnd, AlignSafety::Safe))]
        );
        assert_eq!(
            parse_str("align-self", "self-start").unwrap(),
            [Decl::AlignSelf(a(ItemAlign::SelfStart, AlignSafety::Default))]
        );
        assert_eq!(
            parse_str("place-content", "center safe end").unwrap(),
            [
                Decl::AlignContent(a(ContentAlign::Center, AlignSafety::Default)),
                Decl::JustifyContent(a(ContentAlign::End, AlignSafety::Safe)),
            ]
        );
        // Only a positional alignment can be safe.
        for (name, value) in [
            ("justify-content", "safe space-between"),
            ("align-content", "unsafe stretch"),
            ("align-items", "safe baseline"),
            ("align-self", "safe auto"),
            ("align-items", "safe normal"),
            ("justify-content", "safe"),
            ("justify-content", "end safe"),
        ] {
            assert!(parse_str(name, value).is_err(), "{name}: {value}");
        }
    }

    #[test]
    fn text_overflow_parses() {
        assert_eq!(
            parse_str("text-overflow", "ellipsis").unwrap(),
            [Decl::TextOverflow(TextOverflow::Ellipsis)]
        );
        assert_eq!(
            parse_str("text-overflow", "CLIP").unwrap(),
            [Decl::TextOverflow(TextOverflow::Clip)]
        );
        assert!(matches!(
            parse_str("text-overflow", "fade"),
            Err(DeclError::Invalid { .. })
        ));
        assert!(matches!(
            parse_str("text-overflow", "\"--\""),
            Err(DeclError::UnsupportedValue { .. })
        ));
    }

    #[test]
    fn text_shadow_parses() {
        let v = parse_str("text-shadow", "0 1px 2px rgba(0,0,0,.5), red 1px 1px").unwrap();
        let [Decl::TextShadow(s)] = &v[..] else { panic!("{v:?}") };
        assert_eq!(
            (s.len(), s[0].blur, s[1].color),
            (2, Length::Px(2.0), ColorValue::Color(Color::from_hex(0xff0000)))
        );
        assert_eq!(
            parse_str("text-shadow", "none").unwrap(),
            [Decl::TextShadow(Arc::from([]))]
        );
        for v in ["inset 1px 1px red", "1px 1px 1px 1px", "1px red"] {
            assert!(
                matches!(parse_str("text-shadow", v), Err(DeclError::Invalid { .. })),
                "{v}"
            );
        }
    }

    #[test]
    fn border_styles_parse() {
        let styles = [
            ("dotted", BorderStyle::Dotted),
            ("double", BorderStyle::Double),
            ("groove", BorderStyle::Groove),
            ("ridge", BorderStyle::Ridge),
            ("inset", BorderStyle::Inset),
            ("outset", BorderStyle::Outset),
        ];
        for (name, style) in styles {
            assert_eq!(
                parse_str("border-top-style", name).unwrap(),
                [Decl::BorderStyle(0, style)]
            );
            assert_eq!(parse_str("outline-style", name).unwrap(), [Decl::OutlineStyle(style)]);
        }
        let border = parse_str("border", "3px RIDGE red").unwrap();
        assert!(
            (0..4).all(|i| border.contains(&Decl::BorderStyle(i, BorderStyle::Ridge))),
            "{border:?}"
        );
    }

    #[test]
    fn outline_parses() {
        let red = ColorValue::Color(Color::from_hex(0xff0000));
        assert_eq!(
            parse_str("outline", "red 2px dashed").unwrap(),
            [
                Decl::OutlineWidth(Length::Px(2.0)),
                Decl::OutlineStyle(BorderStyle::Dashed),
                Decl::OutlineColor(red)
            ]
        );
        assert_eq!(
            parse_str("outline", "none").unwrap(),
            [
                Decl::OutlineWidth(Length::Px(3.0)),
                Decl::OutlineStyle(BorderStyle::None),
                Decl::OutlineColor(ColorValue::CurrentColor)
            ]
        );
        assert_eq!(
            parse_str("outline", "auto").unwrap()[1],
            Decl::OutlineStyle(BorderStyle::Solid)
        );
        assert_eq!(
            parse_str("outline-color", "auto").unwrap(),
            [Decl::OutlineColor(ColorValue::CurrentColor)]
        );
        assert_eq!(
            parse_str("outline-offset", "-2px").unwrap(),
            [Decl::OutlineOffset(Length::Px(-2.0))]
        );
        for (name, value) in [
            ("outline", "2px 3px"),
            ("outline", "solid dashed"),
            ("outline-style", "hidden"),
            ("outline-width", "50%"),
        ] {
            assert!(
                matches!(parse_str(name, value), Err(DeclError::Invalid { .. })),
                "{name}: {value}"
            );
        }
        assert!(matches!(
            parse_str("outline-color", "invert"),
            Err(DeclError::UnsupportedValue { .. })
        ));
    }

    #[test]
    fn font_shorthand_expands() {
        let family = |s| parse_str("font-family", s).unwrap().remove(0);
        assert_eq!(
            parse_str("font", "bold 14px/1.5 Inter, sans-serif").unwrap(),
            [
                Decl::FontStyle(FontStyle::Normal),
                Decl::FontWeight(FontWeightValue::Absolute(700)),
                Decl::FontSize(FontSizeValue::Length(Length::Px(14.0))),
                Decl::LineHeight(LineHeightValue::Number(1.5)),
                family("Inter, sans-serif"),
            ]
        );
        assert_eq!(
            parse_str("font", "600 italic 1.25em \"Fira Code\"").unwrap(),
            [
                Decl::FontStyle(FontStyle::Italic),
                Decl::FontWeight(FontWeightValue::Absolute(600)),
                Decl::FontSize(FontSizeValue::Length(Length::Em(1.25))),
                Decl::LineHeight(LineHeightValue::Normal),
                family("\"Fira Code\""),
            ]
        );
        assert_eq!(
            parse_str("font", "normal normal normal normal small serif").unwrap()[2],
            Decl::FontSize(FontSizeValue::Px(13.0))
        );
        assert_eq!(
            parse_str("font", "0 serif").unwrap()[2],
            Decl::FontSize(FontSizeValue::Length(Length::Px(0.0)))
        );
        for v in [
            "14px",
            "bold serif",
            "italic italic 12px serif",
            "bold 12px/ serif",
            "1001 12px serif",
            "x 12px serif",
        ] {
            assert!(matches!(parse_str("font", v), Err(DeclError::Invalid { .. })), "{v}");
        }
        for v in ["small-caps 12px serif", "condensed 12px serif", "caption"] {
            assert!(
                matches!(parse_str("font", v), Err(DeclError::UnsupportedValue { .. })),
                "{v}"
            );
        }
    }

    #[test]
    fn text_transform_parses() {
        assert_eq!(
            parse_str("text-transform", "Uppercase").unwrap(),
            [Decl::TextTransform(TextTransform::Uppercase)]
        );
        assert_eq!(
            parse_str("text-transform", "capitalize").unwrap(),
            [Decl::TextTransform(TextTransform::Capitalize)]
        );
        assert!(matches!(
            parse_str("text-transform", "full-width"),
            Err(DeclError::UnsupportedValue { .. })
        ));
        assert!(matches!(
            parse_str("text-transform", "upper"),
            Err(DeclError::Invalid { .. })
        ));
        // Each word's first letter, after any punctuation, but not a letter after a digit or an apostrophe.
        let case = |t: TextTransform, s: &str| {
            let mut out = String::new();
            let mut in_word = false;
            for c in s.chars() {
                if c.is_whitespace() {
                    in_word = false;
                    out.push(c);
                } else {
                    t.push(c, &mut in_word, &mut out);
                }
            }
            out
        };
        assert_eq!(
            case(TextTransform::Capitalize, "hello (big) world, it's 1st élan"),
            "Hello (Big) World, It's 1st Élan"
        );
        assert_eq!(case(TextTransform::Uppercase, "straße"), "STRASSE");
        assert_eq!(case(TextTransform::Lowercase, "ÉLAN Now"), "élan now");
        assert_eq!(case(TextTransform::None, "As Is"), "As Is");
    }

    #[test]
    fn text_decoration_parses() {
        let lines = |underline, overline, line_through| DecorationLines {
            underline,
            overline,
            line_through,
        };
        let red = ColorValue::Color(Color::from_hex(0xff0000));
        assert_eq!(
            parse_str("text-decoration", "underline").unwrap(),
            [
                Decl::TextDecorationLine(lines(true, false, false)),
                Decl::TextDecorationColor(ColorValue::CurrentColor),
                Decl::TextDecorationStyle(DecorationStyle::Solid)
            ]
        );
        assert_eq!(
            parse_str("text-decoration", "red wavy overline UNDERLINE").unwrap(),
            [
                Decl::TextDecorationLine(lines(true, true, false)),
                Decl::TextDecorationColor(red),
                Decl::TextDecorationStyle(DecorationStyle::Wavy)
            ]
        );
        assert_eq!(
            parse_str("text-decoration", "none").unwrap()[0],
            Decl::TextDecorationLine(lines(false, false, false))
        );
        assert_eq!(
            parse_str("text-decoration-line", "line-through").unwrap(),
            [Decl::TextDecorationLine(lines(false, false, true))]
        );
        assert_eq!(
            parse_str("text-decoration-color", "red").unwrap(),
            [Decl::TextDecorationColor(red)]
        );
        for (v, style) in [
            ("solid", DecorationStyle::Solid),
            ("double", DecorationStyle::Double),
            ("Dotted", DecorationStyle::Dotted),
            ("dashed", DecorationStyle::Dashed),
            ("wavy", DecorationStyle::Wavy),
        ] {
            assert_eq!(
                parse_str("text-decoration-style", v).unwrap(),
                [Decl::TextDecorationStyle(style)]
            );
        }
        for (name, value) in [
            ("text-decoration", "underline underline"),
            ("text-decoration", "underline dashed wavy"),
            ("text-decoration", "underline red blue"),
            ("text-decoration", "none underline"),
            ("text-decoration-line", "red"),
            ("text-decoration-style", "thick"),
        ] {
            assert!(
                matches!(parse_str(name, value), Err(DeclError::Invalid { .. })),
                "{name}: {value}"
            );
        }
        assert!(matches!(
            parse_str("text-decoration-line", "blink"),
            Err(DeclError::UnsupportedValue { .. })
        ));
    }

    #[test]
    fn shorthands_expand() {
        let d = parse_str("margin", "1px auto").unwrap();
        assert_eq!(d[1], Decl::Margin(1, LengthAuto::Auto));
        assert_eq!(d[2], Decl::Margin(2, LengthAuto::Length(Length::Px(1.0))));
        let d = parse_str("border", "2px dashed #000").unwrap();
        assert_eq!(d.len(), 12);
        let d = parse_str("flex", "1").unwrap();
        assert_eq!(
            d,
            [
                Decl::FlexGrow(1.0),
                Decl::FlexShrink(1.0),
                Decl::FlexBasis(Size::Length(Length::Percent(0.0)))
            ]
        );
        assert_eq!(parse_str("flex", "content").unwrap()[2], Decl::FlexBasis(Size::Content));
        assert_eq!(
            parse_str("flex-basis", "content").unwrap(),
            [Decl::FlexBasis(Size::Content)]
        );
        assert!(parse_str("width", "content").is_err());
        assert_eq!(
            parse_str("border-top-left-radius", "4px").unwrap(),
            [Decl::BorderRadius(0, Length::Px(4.0))]
        );
        assert_eq!(parse_str("border-left-color", "red").unwrap().len(), 1);
    }

    #[test]
    fn dash_arrays_take_commas_or_spaces() {
        let px = Length::Px;
        assert_eq!(
            parse_str("stroke-dasharray", "4, 2 1em").unwrap(),
            [Decl::StrokeDasharray(Arc::from([px(4.0), px(2.0), Length::Em(1.0)]))]
        );
        assert_eq!(
            parse_str("stroke-dasharray", "none").unwrap(),
            [Decl::StrokeDasharray(Arc::from([]))]
        );
        assert!(parse_str("stroke-dasharray", "-1 2").is_err());
        assert!(parse_str("stroke-dasharray", "1 red").is_err());
        assert_eq!(
            parse_str("stroke-dashoffset", "-3").unwrap(),
            [Decl::StrokeDashoffset(px(-3.0))]
        );
    }

    #[test]
    fn svg_paints_name_gradients() {
        let url = |id: &str, fallback| {
            Decl::Fill(SvgFill::Url {
                id: id.into(),
                fallback,
            })
        };
        assert_eq!(parse_str("fill", "url(#sky)").unwrap(), [url("sky", None)]);
        assert_eq!(parse_str("fill", "url(\"#sky\") none").unwrap(), [url("sky", None)]);
        assert_eq!(
            parse_str("fill", "url(#sky) #ff0000").unwrap(),
            [url("sky", Some(ColorValue::Color(Color::from_hex(0xff0000))))]
        );
        assert_eq!(parse_str("stroke", "none").unwrap(), [Decl::Stroke(SvgFill::None)]);
        assert!(parse_str("fill", "url(sky)").is_err());
        assert!(parse_str("fill", "url(#sky) red blue").is_err());
        assert_eq!(parse_str("stop-opacity", "40%").unwrap(), [Decl::StopOpacity(0.4)]);
        assert_eq!(
            parse_str("stop-color", "currentColor").unwrap(),
            [Decl::StopColor(ColorValue::CurrentColor)]
        );
    }

    #[test]
    fn masks_take_urls_and_gradients() {
        assert_eq!(
            parse_str("mask", "url(#fade)").unwrap(),
            [Decl::Mask(MaskValue::Url("fade".into()))]
        );
        assert_eq!(parse_str("mask-image", "none").unwrap(), [Decl::Mask(MaskValue::None)]);
        assert!(matches!(
            &parse_str("mask-image", "linear-gradient(black, transparent)").unwrap()[..],
            [Decl::Mask(MaskValue::Image(_))]
        ));
        assert_eq!(
            parse_str("mask-type", "alpha").unwrap(),
            [Decl::MaskType(MaskType::Alpha)]
        );
        for bad in [
            "url(icon.png)",
            "red",
            "linear-gradient(red, blue), linear-gradient(red, blue)",
        ] {
            assert!(parse_str("mask", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn clip_paths_take_urls_and_shapes() {
        let shape = |v: &str| match &parse_str("clip-path", v).unwrap()[..] {
            [Decl::ClipPath(ClipPathValue::Shape(s))] => (**s).clone(),
            other => panic!("{v}: {other:?}"),
        };
        assert_eq!(
            parse_str("clip-path", "url(#round)").unwrap(),
            [Decl::ClipPath(ClipPathValue::Url("round".into()))]
        );
        assert_eq!(
            parse_str("clip-path", "none").unwrap(),
            [Decl::ClipPath(ClipPathValue::None)]
        );
        let (px, pc) = (Length::Px, Length::Percent);
        assert_eq!(
            shape("inset(10px 20% round 4px)"),
            BasicShape::Inset {
                insets: [px(10.0), pc(20.0), px(10.0), pc(20.0)],
                radii: [px(4.0); 4]
            }
        );
        assert_eq!(
            shape("circle()"),
            BasicShape::Circle {
                radius: ShapeRadius::ClosestSide,
                at: (pc(50.0), pc(50.0))
            }
        );
        assert_eq!(
            shape("circle(40px at right 10px)"),
            BasicShape::Circle {
                radius: ShapeRadius::Length(px(40.0)),
                at: (pc(100.0), px(10.0))
            }
        );
        assert_eq!(
            shape("ellipse(farthest-side 30% at top)"),
            BasicShape::Ellipse {
                rx: ShapeRadius::FarthestSide,
                ry: ShapeRadius::Length(pc(30.0)),
                at: (pc(50.0), pc(0.0))
            }
        );
        assert_eq!(
            shape("polygon(evenodd, 0 0, 100% 0, 50% 100%)"),
            BasicShape::Polygon {
                rule: FillRule::EvenOdd,
                points: Arc::from([(px(0.0), px(0.0)), (pc(100.0), px(0.0)), (pc(50.0), pc(100.0))])
            }
        );
        assert_eq!(
            shape("path('M0 0 L10 0 L5 10 Z')"),
            BasicShape::Path {
                rule: FillRule::NonZero,
                d: "M0 0 L10 0 L5 10 Z".into()
            }
        );
        for bad in [
            "circle(-1px)",
            "polygon(0 0,)",
            "inset()",
            "url(round)",
            "star(5)",
            "circle(1px at nowhere)",
        ] {
            assert!(parse_str("clip-path", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn transforms_parse_in_order() {
        use TransformFn::*;
        let d = parse_str(
            "transform",
            "translate(10px, 50%) rotate(0.25turn) scale(2) skewX(10deg)",
        )
        .unwrap();
        let Decl::Transform(t) = &d[0] else { panic!() };
        assert_eq!(
            t[..],
            [
                Translate(Length::Px(10.0), Length::Percent(50.0)),
                Rotate(90.0),
                Scale(2.0, 2.0),
                Skew(10.0, 0.0)
            ]
        );
        let d = parse_str("transform", "matrix(1, 0, 0, 1, 5, 6) translateY(3px) scaleX(50%)").unwrap();
        let Decl::Transform(t) = &d[0] else { panic!() };
        assert_eq!(
            t[..],
            [
                Matrix([1.0, 0.0, 0.0, 1.0, 5.0, 6.0]),
                Translate(Length::ZERO, Length::Px(3.0)),
                Scale(0.5, 1.0)
            ]
        );
        assert_eq!(
            parse_str("transform", "none").unwrap(),
            [Decl::Transform(Arc::from([]))]
        );
        for bad in [
            "rotate(10px)",
            "translate(1px, 2px, 3px)",
            "scale()",
            "rotate(10deg) red",
            "perspective(10px)",
        ] {
            assert!(parse_str("transform", bad).is_err(), "{bad}");
        }
        let origin = |v| parse_str("transform-origin", v).unwrap();
        assert_eq!(
            origin("top left"),
            [Decl::TransformOrigin(Length::Percent(0.0), Length::Percent(0.0))]
        );
        assert_eq!(
            origin("right"),
            [Decl::TransformOrigin(Length::Percent(100.0), Length::Percent(50.0))]
        );
        assert_eq!(
            origin("center bottom"),
            [Decl::TransformOrigin(Length::Percent(50.0), Length::Percent(100.0))]
        );
        assert_eq!(
            origin("4px 25%"),
            [Decl::TransformOrigin(Length::Px(4.0), Length::Percent(25.0))]
        );
    }

    #[test]
    fn repeating_and_conic_gradients_parse() {
        let first = |name, v| match &parse_str(name, v).unwrap()[0] {
            Decl::BackgroundImage(Some(g)) => match &g[0] {
                BgImage::Gradient(g) => g.clone(),
                url => panic!("{url:?}"),
            },
            Decl::Mask(MaskValue::Image(g)) => (**g).clone(),
            other => panic!("{name}: {other:?}"),
        };
        for name in ["background", "background-image", "mask-image"] {
            assert!(
                first(name, "repeating-linear-gradient(red 0 4px, blue 4px 8px)").repeating,
                "{name}"
            );
            let g = first(name, "conic-gradient(red, blue)");
            assert_eq!(
                (g.kind, g.repeating),
                (
                    GradientKind::Conic {
                        from: 0.0,
                        center: (Length::Percent(50.0), Length::Percent(50.0))
                    },
                    false
                ),
                "{name}"
            );
            assert!(first(name, "repeating-conic-gradient(red 0 10deg, blue 10deg 20deg)").repeating);
        }
        // From an angle, at a position; stops at angles and percentages, all percentages of a turn.
        let g = first(
            "background",
            "conic-gradient(from 0.25turn at 10px top, red 90deg, blue 50% 75%, green)",
        );
        assert_eq!(
            g.kind,
            GradientKind::Conic {
                from: 90.0,
                center: (Length::Px(10.0), Length::Percent(0.0))
            }
        );
        let at: Vec<_> = g.stops.iter().map(|s| s.position).collect();
        let pc = |v| Some(Length::Percent(v));
        assert_eq!(at, [pc(25.0), pc(50.0), pc(75.0), None]);
        for v in [
            "conic-gradient(red 10px, blue)",
            "conic-gradient(from 10px, red, blue)",
            "conic-gradient(at left left left, red, blue)",
            "conic-gradient(from 10deg red, blue)",
        ] {
            assert!(parse_str("background-image", v).is_err(), "{v}");
        }
    }

    #[test]
    fn backgrounds_take_image_urls() {
        let urls = |name, v| match &parse_str(name, v).unwrap()[0] {
            Decl::BackgroundImage(Some(l)) => l
                .iter()
                .map(|g| match g {
                    BgImage::Url(u) => u.to_string(),
                    BgImage::Gradient(_) => "gradient".into(),
                })
                .collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        assert_eq!(urls("background-image", "url(a.png)"), ["a.png"]);
        assert_eq!(urls("background-image", "URL( 'b c.png' )"), ["b c.png"]);
        assert_eq!(
            urls(
                "background",
                "url(icons/a.png) center / 10px no-repeat, linear-gradient(red, blue) red"
            ),
            ["icons/a.png", "gradient"]
        );
        let d = parse_str("background", "no-repeat url(\"x.png\") 5px 6px").unwrap();
        assert_eq!(d[4], Decl::BackgroundRepeat(Some([[BgRepeat::NoRepeat; 2]].into())));
        for bad in [
            "url()",
            "url(a b)",
            "url(a.png) url(b.png)",
            "url(\"a\" \"b\")",
            "url(a.png) red",
        ] {
            assert!(parse_str("background-image", bad).is_err(), "{bad}");
        }
        assert!(parse_str("background", "url(a.png) url(b.png)").is_err());
    }

    #[test]
    fn backgrounds_take_image_layers_and_a_color() {
        let red = Decl::BackgroundColor(ColorValue::Color(Color::from_hex(0xff0000)));
        let layers = |d: &Decl| match d {
            Decl::BackgroundImage(Some(l)) => l
                .iter()
                .map(|g| matches!(g, BgImage::Gradient(g) if g.repeating))
                .collect::<Vec<_>>(),
            Decl::BackgroundImage(None) => vec![],
            other => panic!("{other:?}"),
        };
        for v in ["linear-gradient(red, blue), red", "linear-gradient(red, blue) red"] {
            let d = parse_str("background", v).unwrap();
            assert_eq!(layers(&d[0]), [false], "{v}");
            assert_eq!(d[1], red, "{v}");
        }
        let d = parse_str("background", "linear-gradient(red, blue)").unwrap();
        assert_eq!(d[1], Decl::BackgroundColor(ColorValue::Color(Color::TRANSPARENT)));
        // Layers keep their order, the first on top.
        let v = "repeating-linear-gradient(red 0 2px, blue 2px 4px), radial-gradient(red, blue), linear-gradient(red, blue) red";
        let d = parse_str("background", v).unwrap();
        assert_eq!(layers(&d[0]), [true, false, false]);
        assert_eq!(d[1], red);
        let d = parse_str(
            "background-image",
            "linear-gradient(red, blue), repeating-radial-gradient(red, blue 4px)",
        )
        .unwrap();
        assert_eq!((d.len(), layers(&d[0])), (1, vec![false, true]));
        let d = parse_str("background", "red").unwrap();
        assert_eq!((layers(&d[0]), &d[1]), (vec![], &red));
        for (name, v) in [
            ("background", "red, linear-gradient(red, blue)"),
            ("background", "linear-gradient(red, blue),"),
            ("background", "linear-gradient(red, blue), , red"),
            ("background", "linear-gradient(red, blue) linear-gradient(red, blue)"),
            ("background-image", "linear-gradient(red, blue), red"),
            ("background-image", "red"),
            ("background-color", "none"),
            ("background-color", "linear-gradient(red, blue)"),
        ] {
            assert!(
                matches!(parse_str(name, v), Err(DeclError::Invalid { .. })),
                "{name}: {v}"
            );
        }
    }

    /// Background layers' positions, sizes and repeats, as longhands and in the shorthand, where each layer has
    /// its own; lists of only initial values are `None`.
    #[test]
    fn background_layers_take_positions_sizes_and_repeats() {
        use BgRepeat::{NoRepeat, Repeat, Round};
        let (px, pc) = (Length::Px, Length::Percent);
        let one = |name, v| match parse_str(name, v).unwrap()[..] {
            [ref d] => d.clone(),
            ref d => panic!("{d:?}"),
        };
        let at = |l: &[(Length, Length)]| Decl::BackgroundPosition(Some(l.into()));
        assert_eq!(
            one("background-position", "right bottom"),
            at(&[(pc(100.0), pc(100.0))])
        );
        assert_eq!(one("background-position", "bottom left"), at(&[(pc(0.0), pc(100.0))]));
        assert_eq!(one("background-position", "10px"), at(&[(px(10.0), pc(50.0))]));
        assert_eq!(
            one("background-position", "center 25%, 5px 6px"),
            at(&[(pc(50.0), pc(25.0)), (px(5.0), px(6.0))])
        );
        assert_eq!(one("background-position", "0% 0%"), Decl::BackgroundPosition(None));
        let size = |l: &[BgSize]| Decl::BackgroundSize(Some(l.into()));
        assert_eq!(
            one("background-size", "10px"),
            size(&[BgSize::Size(Some(px(10.0)), None)])
        );
        assert_eq!(
            one("background-size", "auto 50%, cover, contain"),
            size(&[BgSize::Size(None, Some(pc(50.0))), BgSize::Cover, BgSize::Contain])
        );
        assert_eq!(one("background-size", "auto auto"), Decl::BackgroundSize(None));
        let rep = |l: &[[BgRepeat; 2]]| Decl::BackgroundRepeat(Some(l.into()));
        assert_eq!(one("background-repeat", "repeat-x"), rep(&[[Repeat, NoRepeat]]));
        assert_eq!(
            one("background-repeat", "repeat-y, round, no-repeat repeat"),
            rep(&[[NoRepeat, Repeat], [Round, Round], [NoRepeat, Repeat]])
        );
        assert_eq!(one("background-repeat", "repeat repeat"), Decl::BackgroundRepeat(None));

        // The shorthand: each layer's in any order, the size after the position.
        let d = parse_str(
            "background",
            "linear-gradient(red, blue) center / 10px 20px no-repeat, repeat-x 5px 6px radial-gradient(red, blue) red",
        )
        .unwrap();
        assert_eq!(
            d[1..],
            [
                Decl::BackgroundColor(ColorValue::Color(Color::from_hex(0xff0000))),
                at(&[(pc(50.0), pc(50.0)), (px(5.0), px(6.0))]),
                size(&[BgSize::Size(Some(px(10.0)), Some(px(20.0))), BgSize::AUTO]),
                rep(&[[NoRepeat, NoRepeat], [Repeat, NoRepeat]]),
            ]
        );
        // A plain one resets them.
        let d = parse_str("background", "linear-gradient(red, blue)").unwrap();
        assert_eq!(
            d[2..],
            [
                Decl::BackgroundPosition(None),
                Decl::BackgroundSize(None),
                Decl::BackgroundRepeat(None)
            ]
        );
        for (name, v) in [
            ("background-position", "left left"),
            ("background-position", "10px,"),
            ("background-position", "red"),
            ("background-size", "-1px"),
            ("background-size", "1px 2px 3px"),
            ("background-repeat", "repeat-x repeat"),
            ("background", "linear-gradient(red, blue) / 10px"),
            ("background", "linear-gradient(red, blue) left / 10px top"),
            ("background", "linear-gradient(red, blue) no-repeat repeat-x"),
            ("background-image", "linear-gradient(red, blue) center"),
        ] {
            assert!(
                matches!(parse_str(name, v), Err(DeclError::Invalid { .. })),
                "{name}: {v}"
            );
        }
        for (name, v) in [
            ("background-position", "right 10px bottom 5px"),
            ("background-position", "left 10px top"),
            ("background-repeat", "space"),
            ("background", "linear-gradient(red, blue) space"),
        ] {
            assert!(
                matches!(parse_str(name, v), Err(DeclError::UnsupportedValue { .. })),
                "{name}: {v}"
            );
        }
    }

    #[test]
    fn explains_what_it_refuses() {
        assert_eq!(
            parse_str("colr", "red"),
            Err(DeclError::Unknown {
                suggestion: Some("color")
            })
        );
        assert!(matches!(
            parse_str("table-layout", "fixed"),
            Err(DeclError::Unsupported { .. })
        ));
        assert!(matches!(
            parse_str("float", "inline-start"),
            Err(DeclError::UnsupportedValue { .. })
        ));
        assert!(matches!(
            parse_str("clear", "inline-end"),
            Err(DeclError::UnsupportedValue { .. })
        ));
        assert!(matches!(parse_str("float", "up"), Err(DeclError::Invalid { .. })));
        assert_eq!(
            parse_str("contain", "paint style"),
            Ok(vec![Decl::Contain(Contain {
                layout: false,
                paint: true
            })])
        );
        assert_eq!(
            parse_str("contain", "content"),
            Ok(vec![Decl::Contain(Contain {
                layout: true,
                paint: true
            })])
        );
        assert!(matches!(
            parse_str("contain", "layout size"),
            Err(DeclError::UnsupportedValue { .. })
        ));
        assert!(matches!(
            parse_str("contain", "layout layout"),
            Err(DeclError::Invalid { .. })
        ));
        assert!(matches!(
            parse_str("contain", "none paint"),
            Err(DeclError::Invalid { .. })
        ));
        assert_eq!(parse_str("z-index", "-3").unwrap(), [Decl::ZIndex(Some(-3))]);
        assert_eq!(parse_str("z-index", "auto").unwrap(), [Decl::ZIndex(None)]);
        assert!(parse_str("z-index", "1.5").is_err());
        assert_eq!(
            parse_str("position", "fixed").unwrap(),
            [Decl::Position(Position::Fixed)]
        );
        assert_eq!(
            parse_str("position", "static").unwrap(),
            [Decl::Position(Position::Static)]
        );
        assert!(matches!(
            parse_str("display", "inline-block"),
            Err(DeclError::UnsupportedValue { .. })
        ));
        assert!(matches!(parse_str("width", "red"), Err(DeclError::Invalid { .. })));
        assert!(matches!(parse_str("padding", "-1px"), Err(DeclError::Invalid { .. })));
        assert!(matches!(
            parse_str("-webkit-box-flex", "1"),
            Err(DeclError::Unsupported { .. })
        ));
    }

    #[test]
    fn transitions() {
        use crate::transition::{Animatable as A, Easing as E, StepPosition as SP, TransitionProperty as TP};
        let t = parse_str("transition", "opacity 200ms ease-in, background-color .5s 1s, 0.1s").unwrap();
        assert_eq!(
            t,
            vec![
                Decl::TransitionProperty(Arc::from([TP::One(A::Opacity), TP::One(A::BackgroundColor), TP::All])),
                Decl::TransitionDuration(Arc::from([0.2, 0.5, 0.1])),
                Decl::TransitionDelay(Arc::from([0.0, 1.0, 0.0])),
                Decl::TransitionTimingFunction(Arc::from([E::EASE_IN, E::EASE, E::EASE])),
            ]
        );
        assert_eq!(
            parse_str("transition", "none").unwrap()[0],
            Decl::TransitionProperty(Arc::from([]))
        );
        assert_eq!(
            parse_str("transition", "1s steps(4, jump-start) border-top-color allow-discrete").unwrap()[3],
            Decl::TransitionTimingFunction(Arc::from([E::Steps(4, SP::Start)]))
        );
        assert_eq!(
            parse_str("transition-property", "width, color").unwrap(),
            vec![Decl::TransitionProperty(Arc::from([
                TP::Other("width".into()),
                TP::One(A::Color)
            ]))]
        );
        // Custom properties keep their case; `all` covers them.
        let t = parse_str("transition", "--Glow-Size 2s linear, opacity 1s").unwrap();
        assert_eq!(
            t[0],
            Decl::TransitionProperty(Arc::from([TP::Custom("--Glow-Size".into()), TP::One(A::Opacity)]))
        );
        let list = Transitions {
            property: Arc::from([TP::Custom("--Glow-Size".into()), TP::One(A::Opacity)]),
            duration: Arc::from([2.0, 1.0]),
            delay: Arc::from([0.0]),
            easing: Arc::from([E::LINEAR, E::EASE]),
        };
        assert_eq!(list.of_custom("--Glow-Size").map(|t| t.duration), Some(2.0));
        assert_eq!(list.of_custom("--glow-size"), None);
        assert_eq!(list.of(A::Opacity).map(|t| t.duration), Some(1.0));
        assert_eq!(
            Transitions {
                property: Arc::from([TP::All]),
                ..list
            }
            .of_custom("--x")
            .map(|t| t.duration),
            Some(2.0)
        );
        assert_eq!(
            parse_str("transition-timing-function", "cubic-bezier(0.1, -0.5, 0.9, 1.5)").unwrap(),
            vec![Decl::TransitionTimingFunction(Arc::from([E::CubicBezier([
                0.1, -0.5, 0.9, 1.5
            ])]))]
        );
        for (name, bad) in [
            ("transition", "none, opacity 1s"),
            ("transition", "opacity 1s 2s 3s"),
            ("transition", "opacity color 1s"),
            ("transition", "-1s"),
            ("transition", "opacity 1s,"),
            ("transition-duration", "0"),
            ("transition-duration", "-1s"),
            ("transition-delay", "1px"),
            ("transition-property", "opacity, none"),
            ("transition-property", "inherit"),
            ("transition-timing-function", "cubic-bezier(1.5, 0, 1, 1)"),
            ("transition-timing-function", "steps(0)"),
            ("transition-timing-function", "steps(1, jump-none)"),
            ("transition-timing-function", "bounce"),
        ] {
            assert!(
                matches!(parse_str(name, bad), Err(DeclError::Invalid { .. })),
                "{name}: {bad}"
            );
        }
        assert!(matches!(
            parse_str("transition-timing-function", "linear(0, 0.5 50%, 1)"),
            Err(DeclError::UnsupportedValue { .. })
        ));
    }
}
