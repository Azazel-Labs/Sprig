//! Computed styles: one compact struct per element, every property a typed field.

use std::sync::{Arc, LazyLock};

use crate::values::{
    BgImage, BgRepeat, BgSize, Color, ColorValue, FilterFn, Gradient, GridAreas, GridLine, Length, LengthAuto,
    LengthCtx, Root, Shadow, Size, Track, TrackSize, TransformFn,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    None,
    Block,
    /// A block that starts a formatting context of its own: its children's margins don't collapse through it.
    FlowRoot,
    Flex,
    Grid,
    /// Text run: contributes its text and text styles to the paragraph it's in.
    Inline,
    /// An inline box (`inline-block`): sits in its line as a glyph does, as wide as its content up to the line's
    /// width, and lays out its children as a `flow-root` does.
    InlineBlock,
    /// An inline box that lays out its children as `flex` does.
    InlineFlex,
    /// An inline box that lays out its children as `grid` does.
    InlineGrid,
}

impl Display {
    /// Whether it's an inline box (`inline-block`, `inline-flex` or `inline-grid`): one box in a line of text.
    pub fn is_inline_box(self) -> bool {
        matches!(self, Display::InlineBlock | Display::InlineFlex | Display::InlineGrid)
    }

    /// How it lays out its children: an inline box as the block it is inside (`inline-flex` as `flex`), anything
    /// else as itself.
    pub fn inner(self) -> Display {
        match self {
            Display::InlineBlock => Display::FlowRoot,
            Display::InlineFlex => Display::Flex,
            Display::InlineGrid => Display::Grid,
            d => d,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    /// In flow, where it falls; its insets do nothing.
    Static,
    /// In flow, moved by its insets; the containing block of absolutely positioned descendants.
    Relative,
    /// Out of flow, placed against its nearest positioned ancestor (or one with a transform, filter or
    /// containment), or the viewport.
    Absolute,
    /// Out of flow, placed against the viewport, unless an ancestor's transform, filter or containment holds it.
    Fixed,
}

impl Position {
    /// Whether the box is taken out of flow: `absolute` or `fixed`.
    pub fn out_of_flow(self) -> bool {
        matches!(self, Position::Absolute | Position::Fixed)
    }

    /// Whether the box is positioned: anything but `static`.
    pub fn positioned(self) -> bool {
        self != Position::Static
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxSizing {
    ContentBox,
    BorderBox,
}

/// `float`. A floated box is block-level: it leaves inline runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Float {
    None,
    Left,
    Right,
}

/// `contain`: the containment a box has. Layout and paint containment each make it a formatting context of its
/// own (it holds its floats, and its margins don't collapse with its children's); layout containment also leaves
/// it without a baseline, and paint containment clips what overflows its padding box. Style containment has
/// nothing to scope in Sprig, which has no counters or quotes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Contain {
    pub layout: bool,
    pub paint: bool,
}

/// `clear`: which earlier floats a block moves below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clear {
    None,
    Left,
    Right,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overflow {
    Visible,
    Hidden,
    Scroll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexWrap {
    NoWrap,
    Wrap,
    WrapReverse,
    /// `balance` (or `wrap balance`): wraps, sharing the items out so the longest line is as short as it can be.
    Balance,
    /// `wrap-reverse balance`.
    BalanceReverse,
}

/// `justify-content` and `align-content`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentAlign {
    Start,
    End,
    FlexStart,
    FlexEnd,
    Center,
    Stretch,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// `align-items` and `align-self`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemAlign {
    Start,
    End,
    /// The start side in the item's own `direction`, which differs from `Start` in the inline axis when the
    /// item's direction differs from its container's.
    SelfStart,
    /// The end side in the item's own `direction`.
    SelfEnd,
    FlexStart,
    FlexEnd,
    Center,
    Baseline,
    Stretch,
}

/// What an item that overflows its container does with a positional alignment (`end`, `center`, ...): `safe`
/// falls back to `start`, so nothing goes past the start edge where it can't be scrolled to; `unsafe` keeps the
/// alignment. Without either, an absolutely positioned box is kept inside its containing block when it fits and
/// anything else keeps its alignment, as in a browser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlignSafety {
    #[default]
    Default,
    Safe,
    Unsafe,
}

/// An alignment keyword and its [`AlignSafety`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aligned<T> {
    pub keyword: T,
    pub safety: AlignSafety,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridAutoFlow {
    Row,
    Column,
    RowDense,
    ColumnDense,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Solid,
    Dashed,
    /// Round dots as wide as the border, about a dot apart.
    Dotted,
    /// Two lines, each a third of the width, with a third between.
    Double,
    /// Carved in: the outer half shaded as `Inset`, the inner as `Outset`.
    Groove,
    /// Raised: the outer half shaded as `Outset`, the inner as `Inset`.
    Ridge,
    /// The box looks sunk: top and left darker, bottom and right lighter.
    Inset,
    /// The box looks raised: top and left lighter, bottom and right darker.
    Outset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontStyle {
    Normal,
    Italic,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineHeight {
    Normal,
    /// A multiple of the font size; children inherit the number, not the result.
    Number(f32),
    /// Pixels (lengths are resolved where they're declared).
    Px(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Start,
    End,
    Left,
    Right,
    Center,
    /// `-webkit-left`, `-webkit-right` and `-webkit-center`: aligned so, and blocks narrower than their container
    /// with auto margins across are pushed the same way.
    LegacyLeft,
    LegacyRight,
    LegacyCenter,
}

/// `direction`: which way inline content runs, and so where a line's start is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextDirection {
    #[default]
    Ltr,
    Rtl,
}

/// The lines `text-decoration-line` draws through text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecorationLines {
    pub underline: bool,
    pub overline: bool,
    pub line_through: bool,
}

/// `text-decoration-style`: how a decoration line is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DecorationStyle {
    #[default]
    Solid,
    /// Two lines, each as thick as a solid one, a line's thickness apart.
    Double,
    /// Square dots as wide as the line is thick, a dot apart.
    Dotted,
    /// Dashes three times as long as the line is thick, as far apart.
    Dashed,
    Wavy,
}

/// One decoration line: the color and style of the element that declared it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decoration {
    pub color: Color,
    pub style: DecorationStyle,
}

/// The decoration lines drawn through an element's text: its own and those its ancestors propagate to it, each
/// in the color and style of the element that declared it (the innermost, when two declare the same line).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Decorations {
    pub underline: Option<Decoration>,
    pub overline: Option<Decoration>,
    pub line_through: Option<Decoration>,
}

impl Decorations {
    pub fn is_none(&self) -> bool {
        self.underline.is_none() && self.overline.is_none() && self.line_through.is_none()
    }
}

/// `vertical-align`: where an inline element, inline box or image sits up and down in its line, against its
/// parent's baseline and font. Not inherited, but what's in the element moves with it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum VerticalAlign {
    #[default]
    Baseline,
    /// Lowered a fifth of the parent's font size.
    Sub,
    /// Raised a third of the parent's font size.
    Super,
    /// Its top at the top of the parent's font.
    TextTop,
    /// Its bottom at the bottom of the parent's font.
    TextBottom,
    /// Its middle half the parent's x-height above the baseline (an x-height is taken as half an em).
    Middle,
    /// Its top at the top of the line.
    Top,
    /// Its bottom at the bottom of the line.
    Bottom,
    /// Raised this many pixels (lowered if negative).
    Px(f32),
    /// Raised this share (100 is all) of its own line height.
    Percent(f32),
}

/// A part of `content`: a string, or the value of one of the element's attributes, read when the content is made.
#[derive(Clone, Debug, PartialEq)]
pub enum ContentPart {
    Text(Arc<str>),
    /// `attr(name)`: the attribute's value, or nothing without one.
    Attr(Arc<str>),
}

/// `content`: what an element's `::before` or `::after` holds. With `normal` or `none` it isn't made.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Content {
    #[default]
    Normal,
    None,
    /// Its parts, one after the other (`""` is none, an empty box).
    Parts(Arc<[ContentPart]>),
}

/// An element's `::before` and `::after` styles, each when it has content and is displayed: what they're made
/// from. Kept in the element's style, so that what changes them changes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Generated {
    pub before: Option<ComputedStyle>,
    pub after: Option<ComputedStyle>,
}

/// `text-transform`: the case text is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextTransform {
    None,
    Uppercase,
    Lowercase,
    /// The first letter of each word in upper case.
    Capitalize,
}

impl TextTransform {
    /// Pushes `c`, which isn't whitespace, to `out` in this case. `in_word` says whether a letter or digit came
    /// since the last whitespace, which `Capitalize` needs; it's updated, and whitespace should clear it.
    pub fn push(self, c: char, in_word: &mut bool, out: &mut String) {
        let first = !*in_word;
        *in_word |= c.is_alphanumeric();
        match self {
            TextTransform::None => out.push(c),
            TextTransform::Uppercase => out.extend(c.to_uppercase()),
            TextTransform::Lowercase => out.extend(c.to_lowercase()),
            TextTransform::Capitalize if first && c.is_alphabetic() => out.extend(c.to_uppercase()),
            TextTransform::Capitalize => out.push(c),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhiteSpace {
    Normal,
    NoWrap,
    Pre,
    PreWrap,
}

/// Where a word too wide for its line may break (CSS `overflow-wrap`): only between words (`Normal`), anywhere in it
/// when it overflows (`BreakWord`), or that too and its clusters count for min-content sizing (`Anywhere`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowWrap {
    Normal,
    BreakWord,
    Anywhere,
}

/// Where words break (CSS `word-break`): between them (`Normal`), at any cluster to fill each line (`BreakAll`), or
/// as `overflow-wrap: anywhere` has it (`BreakWord`). `keep-all` reads as `Normal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordBreak {
    Normal,
    BreakAll,
    BreakWord,
}

/// What a line that overflows its clipping container shows at the end: nothing more (`Clip`), or `…`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextOverflow {
    Clip,
    Ellipsis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Visible,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerEvents {
    Auto,
    None,
}

/// `object-fit`: how an image fills its element's content box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ObjectFit {
    /// Stretched to the box.
    #[default]
    Fill,
    /// As big as fits whole, keeping its shape.
    Contain,
    /// As small as covers the box, keeping its shape; what's past the box is cut.
    Cover,
    /// At its own size.
    None,
    /// At its own size, or as `contain` when that's smaller.
    ScaleDown,
}

/// `image-rendering`: how an image drawn bigger than it is fills the pixels between its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageRendering {
    /// Blended between its pixels.
    #[default]
    Auto,
    /// Each pixel a square of its color (`pixelated`, or `crisp-edges`): for pixel art. Drawn smaller, it's
    /// blended as `auto` is.
    Pixelated,
}

/// `user-select`: whether the user can select the element's text with the pointer. `auto` takes the parent's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserSelect {
    None,
    Text,
}

/// `isolation`: whether an element with `opacity` below 1 draws into a layer of its own, composited at its opacity
/// (`isolate`, as a browser always does), or multiplies the alpha of everything it draws by its opacity (`auto`,
/// Sprig's default: no offscreen pass, but overlapping parts show through each other).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Isolation {
    #[default]
    Auto,
    Isolate,
}

/// `scrollbar-width`: how wide a scroll container's scrollbars are drawn, or that they aren't (it still scrolls).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarWidth {
    #[default]
    Auto,
    Thin,
    None,
}

/// `touch-action`: what a touch that starts on the element may do by itself. A drag it doesn't allow (or a
/// pinch) is the page's pointer drag instead, as a game's on-screen stick or a drawing canvas wants. An element's
/// own value narrows what its ancestors allow, up to the scroll container the touch would move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TouchAction {
    /// A sideways drag scrolls.
    pub pan_x: bool,
    /// An up-and-down drag scrolls.
    pub pan_y: bool,
    /// Two fingers pinch to zoom (the host's to do).
    pub pinch_zoom: bool,
}

impl TouchAction {
    /// `auto`: everything.
    pub const AUTO: TouchAction = TouchAction {
        pan_x: true,
        pan_y: true,
        pinch_zoom: true,
    };
    /// `none`: nothing.
    pub const NONE: TouchAction = TouchAction {
        pan_x: false,
        pan_y: false,
        pinch_zoom: false,
    };

    /// What both allow.
    pub fn and(self, other: TouchAction) -> TouchAction {
        TouchAction {
            pan_x: self.pan_x && other.pan_x,
            pan_y: self.pan_y && other.pan_y,
            pinch_zoom: self.pinch_zoom && other.pinch_zoom,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    NonZero,
    EvenOdd,
}

/// Where an svg `text` chunk sits on its `x`: its start, middle or end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAnchor {
    Start,
    Middle,
    End,
}

/// Which line of svg text sits on its `y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DominantBaseline {
    /// The alphabetic baseline (`auto`, `alphabetic`).
    Alphabetic,
    /// Half the x-height above the baseline, taken as a quarter of an em (an x-height of half an em).
    Middle,
    /// Midway between the ascent and the descent.
    Central,
    /// The hanging baseline, taken as 80% of the ascent.
    Hanging,
    /// The top of the ascent (`text-top`, `text-before-edge`).
    TextTop,
    /// The bottom of the descent (`text-bottom`, `text-after-edge`, `ideographic`).
    TextBottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineJoin {
    Miter,
    Round,
    Bevel,
}

/// How svg shapes are painted: SVG's `fill` and `stroke` properties, all inherited. Shared between elements
/// until one sets them.
/// What an svg shape's `fill` or `stroke` paints with.
#[derive(Clone, Debug, PartialEq)]
pub enum SvgFill {
    None,
    Color(ColorValue),
    /// A gradient by its element's id, and what to paint when there's no such gradient (nothing, without one).
    Url {
        id: Arc<str>,
        fallback: Option<ColorValue>,
    },
}

/// `clip-path`.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ClipPathValue {
    #[default]
    None,
    /// `url(#id)`: the `clipPath` element with that id.
    Url(Arc<str>),
    /// A basic shape, in the element's border box (an svg shape's bounding box).
    Shape(Arc<BasicShape>),
}

/// `mask` and `mask-image`.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum MaskValue {
    #[default]
    None,
    /// `url(#id)`: the svg `mask` element with that id.
    Url(Arc<str>),
    /// A gradient, whose alpha masks the border box.
    Image(Arc<Gradient>),
}

/// `mask-type`: whether a `mask` element masks by its luminance or its alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MaskType {
    #[default]
    Luminance,
    Alpha,
}

/// A CSS basic shape. Percentages are of the reference box: x of its width, y of its height, and a circle's radius
/// of its diagonal over the square root of 2.
#[derive(Clone, Debug, PartialEq)]
pub enum BasicShape {
    /// Insets from the top, right, bottom and left, and the corner radii from the top left on.
    Inset {
        insets: [Length; 4],
        radii: [Length; 4],
    },
    Circle {
        radius: ShapeRadius,
        at: (Length, Length),
    },
    Ellipse {
        rx: ShapeRadius,
        ry: ShapeRadius,
        at: (Length, Length),
    },
    Polygon {
        rule: FillRule,
        points: Arc<[(Length, Length)]>,
    },
    /// SVG path data, in pixels from the reference box's corner.
    Path {
        rule: FillRule,
        d: Arc<str>,
    },
}

/// A circle's or ellipse's radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShapeRadius {
    Length(Length),
    ClosestSide,
    FarthestSide,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SvgPaint {
    pub fill: SvgFill,
    pub fill_rule: FillRule,
    /// How a `clipPath`'s shape decides what's inside.
    pub clip_rule: FillRule,
    pub fill_opacity: f32,
    pub stroke: SvgFill,
    /// In user units; a percentage is of the viewport's diagonal over the square root of 2.
    pub stroke_width: Length,
    pub stroke_linecap: LineCap,
    pub stroke_linejoin: LineJoin,
    pub stroke_miterlimit: f32,
    pub stroke_opacity: f32,
    /// Dash and gap lengths, in user units; empty is `none`.
    pub stroke_dasharray: Arc<[Length]>,
    pub stroke_dashoffset: Length,
    /// A gradient stop's color and opacity. (Inherited here, where SVG doesn't inherit them; it only differs for a
    /// stop inside an element that sets them.)
    pub stop_color: ColorValue,
    pub stop_opacity: f32,
    pub text_anchor: TextAnchor,
    pub dominant_baseline: DominantBaseline,
}

impl SvgPaint {
    fn initial() -> SvgPaint {
        SvgPaint {
            fill: SvgFill::Color(ColorValue::Color(Color::BLACK)),
            fill_rule: FillRule::NonZero,
            clip_rule: FillRule::NonZero,
            fill_opacity: 1.0,
            stroke: SvgFill::None,
            stroke_width: Length::Px(1.0),
            stroke_linecap: LineCap::Butt,
            stroke_linejoin: LineJoin::Miter,
            stroke_miterlimit: 4.0,
            stroke_opacity: 1.0,
            stroke_dasharray: Arc::from([]),
            stroke_dashoffset: Length::ZERO,
            stop_color: ColorValue::Color(Color::BLACK),
            stop_opacity: 1.0,
            text_anchor: TextAnchor::Start,
            dominant_baseline: DominantBaseline::Alphabetic,
        }
    }
}

/// Top, right, bottom, left.
pub type Sides<T> = [T; 4];
/// Top-left, top-right, bottom-right, bottom-left.
pub type Corners<T> = [T; 4];

/// The line height `normal` is taken as where the font isn't known: for `lh` and `rlh`.
pub const NORMAL_LINE_HEIGHT: f32 = 1.2;

/// An element's computed style.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    // Box.
    pub display: Display,
    pub position: Position,
    /// `z-index`, `None` being `auto`.
    pub z_index: Option<i32>,
    pub inset: Sides<LengthAuto>,
    pub width: Size,
    pub height: Size,
    pub min_width: Size,
    pub min_height: Size,
    pub max_width: Size,
    pub max_height: Size,
    pub aspect_ratio: Option<f32>,
    pub box_sizing: BoxSizing,
    pub float: Float,
    pub clear: Clear,
    pub contain: Contain,
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    /// Not inherited: it's the container's, for the lines in it.
    pub text_overflow: TextOverflow,
    pub margin: Sides<LengthAuto>,
    pub padding: Sides<Length>,
    pub row_gap: Length,
    pub column_gap: Length,
    // Flex.
    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    /// `flex-line-count`: the fewest lines a wrapping container divides its items into.
    pub flex_line_count: u16,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Size,
    pub justify_content: Option<Aligned<ContentAlign>>,
    pub align_content: Option<Aligned<ContentAlign>>,
    pub align_items: Option<Aligned<ItemAlign>>,
    pub align_self: Option<Aligned<ItemAlign>>,
    // Grid.
    pub justify_items: Option<Aligned<ItemAlign>>,
    pub justify_self: Option<Aligned<ItemAlign>>,
    pub grid_template_columns: Arc<[Track]>,
    pub grid_template_rows: Arc<[Track]>,
    /// `grid-template-areas`; `None` is `none`.
    pub grid_template_areas: Option<Arc<GridAreas>>,
    /// Implicit tracks' sizes, used in turn; none is `auto`.
    pub grid_auto_columns: Arc<[TrackSize]>,
    pub grid_auto_rows: Arc<[TrackSize]>,
    pub grid_column: (GridLine, GridLine),
    pub grid_row: (GridLine, GridLine),
    pub grid_auto_flow: GridAutoFlow,
    // Paint.
    pub background_color: ColorValue,
    /// The background's image layers, the first on top; `None` for none.
    pub background_image: Option<Arc<[BgImage]>>,
    /// Each image layer's `background-position`, `-size` and `-repeat` (x then y), a list repeated when it's
    /// shorter than the layers; `None` when every layer has the initial value.
    pub background_position: Option<Arc<[(Length, Length)]>>,
    pub background_size: Option<Arc<[BgSize]>>,
    pub background_repeat: Option<Arc<[[BgRepeat; 2]]>>,
    pub border_width: Sides<Length>,
    pub border_style: Sides<BorderStyle>,
    pub border_color: Sides<ColorValue>,
    pub border_radius: Corners<Length>,
    pub box_shadow: Arc<[Shadow]>,
    /// The outline: a ring `outline_offset` outside the border box, taking no room. `auto` is solid.
    pub outline_width: Length,
    pub outline_style: BorderStyle,
    pub outline_color: ColorValue,
    pub outline_offset: Length,
    pub opacity: f32,
    pub isolation: Isolation,
    /// `filter`: what the element and what it holds pass through as a whole, in order; empty for `none`.
    pub filter: Arc<[FilterFn]>,
    /// `backdrop-filter`: what's drawn under the element (in its stacking context's layer, so far) passes
    /// through, in order, inside its border box; empty for `none`.
    pub backdrop_filter: Arc<[FilterFn]>,
    /// `effect`: the registered effects drawn over the element, in order; `None` for none.
    pub effect: Option<Arc<[Arc<str>]>>,
    /// Empty for `none`.
    pub transform: Arc<[TransformFn]>,
    pub transform_origin: (Length, Length),
    pub clip_path: ClipPathValue,
    pub mask: MaskValue,
    pub mask_type: MaskType,
    /// `border-image-*`; `None` while they're all initial (none is drawn).
    pub border_image: Option<Arc<crate::border_image::BorderImage>>,
    /// `transition-*`; `None` while they're all initial (nothing transitions).
    pub transitions: Option<Arc<crate::transition::Transitions>>,
    /// `animation-*`; `None` while they're all initial (nothing plays).
    pub animations: Option<Arc<crate::animation::Animations>>,
    // Text (inherited).
    pub color: Color,
    /// Whether the element's own declarations set `color` to a color, rather than it being inherited: a
    /// transition of an ancestor's color reaches the text of descendants that inherit it, as in CSS.
    pub color_set: bool,
    pub font_family: Arc<[Arc<str>]>,
    /// Pixels.
    pub font_size: f32,
    pub font_weight: u16,
    pub font_style: FontStyle,
    pub line_height: LineHeight,
    pub text_align: TextAlign,
    pub direction: TextDirection,
    pub white_space: WhiteSpace,
    pub overflow_wrap: OverflowWrap,
    pub word_break: WordBreak,
    pub text_transform: TextTransform,
    /// Shadows under the text, the first on top, their lengths in pixels (inherited as computed).
    pub text_shadow: Arc<[Shadow]>,
    /// `letter-spacing` in pixels, added after each character; `normal` is 0.
    pub letter_spacing: f32,
    /// Where an inline element sits up and down in its line (not inherited).
    pub vertical_align: VerticalAlign,
    /// The element's own `text-decoration-line` (not inherited; see `decorations`).
    pub text_decoration_line: DecorationLines,
    /// The element's own `text-decoration-color` (not inherited).
    pub text_decoration_color: ColorValue,
    /// The element's own `text-decoration-style` (not inherited).
    pub text_decoration_style: DecorationStyle,
    /// The lines drawn through the element's text, set by [`ComputedStyle::finish_decorations`].
    pub decorations: Decorations,
    /// How an image fills its content box, and where it goes in it (both not inherited).
    pub object_fit: ObjectFit,
    pub object_position: (Length, Length),
    pub image_rendering: ImageRendering,
    /// `image-tint` (not inherited): the color an element's images (its `img`, background and border images) are
    /// multiplied by; `None` for `none`.
    pub image_tint: Option<ColorValue>,
    // Interaction.
    pub visibility: Visibility,
    pub cursor: Arc<str>,
    pub pointer_events: PointerEvents,
    pub user_select: UserSelect,
    /// The element's own `touch-action` (not inherited).
    pub touch_action: TouchAction,
    /// The element's own `scrollbar-width` (not inherited).
    pub scrollbar_width: ScrollbarWidth,
    /// `scrollbar-color`: its scrollbars' thumb and track colors, or `None` (`auto`) for Sprig's own.
    pub scrollbar_color: Option<(ColorValue, ColorValue)>,
    // Svg (inherited).
    pub svg: Arc<SvgPaint>,
    /// Custom properties (`--name`), inherited.
    pub custom: Arc<[(Arc<str>, Arc<str>)]>,
    /// What a `::before` or `::after` holds (not inherited; read only of those).
    pub content: Content,
    /// The element's `::before` and `::after`, if it has either (not inherited).
    pub generated: Option<Arc<Generated>>,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        ComputedStyle::initial()
    }
}

impl ComputedStyle {
    /// Every property at its initial value.
    pub fn initial() -> ComputedStyle {
        // Made once: its lists and names are shared, so every element's style starts without allocating.
        static INITIAL: LazyLock<ComputedStyle> = LazyLock::new(ComputedStyle::make_initial);
        INITIAL.clone()
    }

    fn make_initial() -> ComputedStyle {
        let zero = Length::ZERO;
        ComputedStyle {
            display: Display::Inline,
            position: Position::Static,
            z_index: None,
            inset: [LengthAuto::Auto; 4],
            width: Size::Auto,
            height: Size::Auto,
            min_width: Size::Auto,
            min_height: Size::Auto,
            max_width: Size::None,
            max_height: Size::None,
            aspect_ratio: None,
            box_sizing: BoxSizing::ContentBox,
            float: Float::None,
            clear: Clear::None,
            contain: Contain {
                layout: false,
                paint: false,
            },
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            text_overflow: TextOverflow::Clip,
            margin: [LengthAuto::Length(zero); 4],
            padding: [zero; 4],
            row_gap: zero,
            column_gap: zero,
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::NoWrap,
            flex_line_count: 1,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Size::Auto,
            justify_content: None,
            align_content: None,
            align_items: None,
            align_self: None,
            justify_items: None,
            justify_self: None,
            grid_template_columns: Arc::from([]),
            grid_template_rows: Arc::from([]),
            grid_template_areas: None,
            grid_auto_columns: Arc::from([]),
            grid_auto_rows: Arc::from([]),
            grid_column: (GridLine::Auto, GridLine::Auto),
            grid_row: (GridLine::Auto, GridLine::Auto),
            grid_auto_flow: GridAutoFlow::Row,
            background_color: ColorValue::Color(Color::TRANSPARENT),
            background_image: None,
            background_position: None,
            background_size: None,
            background_repeat: None,
            border_width: [Length::Px(3.0); 4],
            border_style: [BorderStyle::None; 4],
            border_color: [ColorValue::CurrentColor; 4],
            border_radius: [zero; 4],
            box_shadow: Arc::from([]),
            outline_width: Length::Px(3.0),
            outline_style: BorderStyle::None,
            outline_color: ColorValue::CurrentColor,
            outline_offset: zero,
            opacity: 1.0,
            isolation: Isolation::Auto,
            filter: Arc::from([]),
            backdrop_filter: Arc::from([]),
            effect: None,
            transform: Arc::from([]),
            transform_origin: (Length::Percent(50.0), Length::Percent(50.0)),
            clip_path: ClipPathValue::None,
            mask: MaskValue::None,
            mask_type: MaskType::Luminance,
            border_image: None,
            transitions: None,
            animations: None,
            color: Color::BLACK,
            color_set: false,
            font_family: Arc::from([Arc::from("sans-serif")]),
            font_size: 16.0,
            font_weight: 400,
            font_style: FontStyle::Normal,
            line_height: LineHeight::Normal,
            text_align: TextAlign::Start,
            direction: TextDirection::Ltr,
            white_space: WhiteSpace::Normal,
            overflow_wrap: OverflowWrap::Normal,
            word_break: WordBreak::Normal,
            text_transform: TextTransform::None,
            text_shadow: Arc::from([]),
            letter_spacing: 0.0,
            vertical_align: VerticalAlign::Baseline,
            text_decoration_line: DecorationLines::default(),
            text_decoration_color: ColorValue::CurrentColor,
            text_decoration_style: DecorationStyle::Solid,
            decorations: Decorations::default(),
            object_fit: ObjectFit::Fill,
            object_position: (Length::Percent(50.0), Length::Percent(50.0)),
            image_rendering: ImageRendering::Auto,
            image_tint: None,
            visibility: Visibility::Visible,
            cursor: Arc::from("auto"),
            pointer_events: PointerEvents::Auto,
            user_select: UserSelect::Text,
            touch_action: TouchAction::AUTO,
            scrollbar_width: ScrollbarWidth::Auto,
            scrollbar_color: None,
            svg: Arc::new(SvgPaint::initial()),
            custom: Arc::from([]),
            content: Content::Normal,
            generated: None,
        }
    }

    /// A child's starting point: the inherited properties from `parent`, the rest initial.
    pub fn inherit(parent: &ComputedStyle) -> ComputedStyle {
        ComputedStyle {
            color: parent.color,
            font_family: parent.font_family.clone(),
            font_size: parent.font_size,
            font_weight: parent.font_weight,
            font_style: parent.font_style,
            line_height: parent.line_height,
            text_align: parent.text_align,
            direction: parent.direction,
            white_space: parent.white_space,
            overflow_wrap: parent.overflow_wrap,
            word_break: parent.word_break,
            text_transform: parent.text_transform,
            text_shadow: parent.text_shadow.clone(),
            letter_spacing: parent.letter_spacing,
            decorations: parent.decorations,
            image_rendering: parent.image_rendering,
            visibility: parent.visibility,
            cursor: parent.cursor.clone(),
            pointer_events: parent.pointer_events,
            user_select: parent.user_select,
            scrollbar_color: parent.scrollbar_color,
            svg: parent.svg.clone(),
            custom: parent.custom.clone(),
            ..ComputedStyle::initial()
        }
    }

    /// Adds the element's own decoration lines, in its `text-decoration-color`, to those it inherited, once its
    /// declarations are applied. An absolutely positioned box's text isn't decorated by its ancestors' lines, as
    /// in CSS: they reach only in-flow descendants.
    pub fn finish_decorations(&mut self) {
        if self.position.out_of_flow() {
            self.decorations = Decorations::default();
        }
        let lines = self.text_decoration_line;
        let color = self.text_decoration_color.resolve(self.color);
        let style = self.text_decoration_style;
        let d = &mut self.decorations;
        for (on, slot) in [
            (lines.underline, &mut d.underline),
            (lines.overline, &mut d.overline),
            (lines.line_through, &mut d.line_through),
        ] {
            if on {
                *slot = Some(Decoration { color, style });
            }
        }
    }

    /// Computes `overflow-x` and `overflow-y` together: one that's `visible` scrolls when the other does, as CSS
    /// has it, so a list that scrolls down scrolls sideways too when a row is too wide. (Beside `hidden` it
    /// stays `visible`, which clips all the same, since `clip` is taken as `hidden`.)
    pub fn finish_overflow(&mut self) {
        match (self.overflow_x, self.overflow_y) {
            (Overflow::Visible, Overflow::Scroll) => self.overflow_x = Overflow::Scroll,
            (Overflow::Scroll, Overflow::Visible) => self.overflow_y = Overflow::Scroll,
            _ => {}
        }
    }

    /// Whether the box clips what overflows its padding box: its overflow isn't visible, or it has paint
    /// containment.
    pub fn clips(&self) -> bool {
        self.overflow_x != Overflow::Visible || self.overflow_y != Overflow::Visible || self.contain.paint
    }

    /// The used border width of a side: zero when its style is `none`.
    pub fn border_px(&self, side: usize, ctx: &LengthCtx) -> f32 {
        if self.border_style[side] == BorderStyle::None {
            0.0
        } else {
            self.border_width[side].to_px(ctx).unwrap_or(0.0).max(0.0)
        }
    }

    /// The line height in pixels, as `lh` has it: [`NORMAL_LINE_HEIGHT`] for `normal`, which style doesn't
    /// know the font's own of.
    #[inline]
    pub fn lh(&self) -> f32 {
        self.line_height_px(NORMAL_LINE_HEIGHT)
    }

    /// The line height in pixels, given the font's own line height (in em) for `normal`.
    pub fn line_height_px(&self, font_line_height_em: f32) -> f32 {
        match self.line_height {
            LineHeight::Normal => font_line_height_em * self.font_size,
            LineHeight::Number(n) => n * self.font_size,
            LineHeight::Px(px) => px,
        }
    }

    /// The relative-length context of this element.
    pub fn length_ctx(&self, root: Root, viewport: (f32, f32)) -> LengthCtx {
        LengthCtx {
            font_size: self.font_size,
            line_height: self.lh(),
            root_font_size: root.font_size,
            root_line_height: root.line_height,
            viewport,
        }
    }

    pub fn custom_property(&self, name: &str) -> Option<&str> {
        self.custom.iter().rev().find(|(n, _)| &**n == name).map(|(_, v)| &**v)
    }
}

/// Whether a box with this style is a stacking context for paint alone, its z-index aside: what it draws is
/// drawn through something it pushes first (a layer, a clip path, a mask, an effect), so a descendant's
/// `z-index` can't lift it out. Layout keeps descendants under such a box (see `sprig-layout`'s paint order).
/// A box that animates is counted, as it may fade or move while its style stays as it is.
pub fn stacks(s: &ComputedStyle) -> bool {
    s.opacity < 1.0
        || s.isolation == Isolation::Isolate
        || !s.filter.is_empty()
        || !s.backdrop_filter.is_empty()
        || !s.transform.is_empty()
        || s.effect.is_some()
        || s.clip_path != ClipPathValue::None
        || !matches!(s.mask, MaskValue::None)
        || s.animations.is_some()
}

/// Whether a style change can move or resize anything, as opposed to only changing pixels: a box's geometry,
/// how its children flow, or how its text shapes. A change that doesn't can skip layout.
pub fn affects_layout(a: &ComputedStyle, b: &ComputedStyle) -> bool {
    let borders = |s: &ComputedStyle| s.border_style.map(|b| b != BorderStyle::None);
    a.display != b.display
        || a.position != b.position
        || a.z_index != b.z_index
        || stacks(a) != stacks(b)
        || (a.transform.is_empty() != b.transform.is_empty())
        || (a.effect.is_some() != b.effect.is_some())
        || a.inset != b.inset
        || a.width != b.width
        || a.height != b.height
        || a.min_width != b.min_width
        || a.min_height != b.min_height
        || a.max_width != b.max_width
        || a.max_height != b.max_height
        || a.aspect_ratio != b.aspect_ratio
        || a.box_sizing != b.box_sizing
        || a.float != b.float
        || a.clear != b.clear
        || a.contain != b.contain
        || a.overflow_x != b.overflow_x
        || a.text_overflow != b.text_overflow
        || a.overflow_y != b.overflow_y
        || a.margin != b.margin
        || a.padding != b.padding
        || a.row_gap != b.row_gap
        || a.column_gap != b.column_gap
        || a.flex_direction != b.flex_direction
        || a.flex_wrap != b.flex_wrap
        || a.flex_line_count != b.flex_line_count
        || a.flex_grow != b.flex_grow
        || a.flex_shrink != b.flex_shrink
        || a.flex_basis != b.flex_basis
        || a.justify_content != b.justify_content
        || a.align_content != b.align_content
        || a.align_items != b.align_items
        || a.align_self != b.align_self
        || a.justify_items != b.justify_items
        || a.justify_self != b.justify_self
        || a.grid_template_columns != b.grid_template_columns
        || a.grid_template_rows != b.grid_template_rows
        || a.grid_template_areas != b.grid_template_areas
        || a.grid_auto_columns != b.grid_auto_columns
        || a.grid_auto_rows != b.grid_auto_rows
        || a.grid_column != b.grid_column
        || a.grid_row != b.grid_row
        || a.grid_auto_flow != b.grid_auto_flow
        || a.border_width != b.border_width
        || borders(a) != borders(b)
        || a.font_family != b.font_family
        || a.font_size != b.font_size
        || a.font_weight != b.font_weight
        || a.font_style != b.font_style
        || a.line_height != b.line_height
        || a.text_align != b.text_align
        || a.direction != b.direction
        || a.white_space != b.white_space
        || a.overflow_wrap != b.overflow_wrap
        || a.word_break != b.word_break
        || a.text_transform != b.text_transform
        || a.letter_spacing != b.letter_spacing
        || a.vertical_align != b.vertical_align
        || a.content != b.content
        || a.generated != b.generated
}
