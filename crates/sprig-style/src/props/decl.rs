//! Declarations: a parsed property value, and why one failed to parse.

use super::*;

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
    /// A CSS-wide keyword, with shorthands expanded to supported longhand names.
    Wide(&'static str, CssWide),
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
    Filter(Arc<[FilterFn]>),
    BackdropFilter(Arc<[FilterFn]>),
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
    OverflowWrap(OverflowWrap),
    WordBreak(WordBreak),
    TextOverflow(TextOverflow),
    TextTransform(TextTransform),
    /// `normal` is 0.
    LetterSpacing(Length),
    Content(Content),
    /// A keyword; a length or percentage is [`Decl::VerticalAlignLength`].
    VerticalAlign(VerticalAlign),
    /// A percentage is of the element's line height.
    VerticalAlignLength(Length),
    TextDecorationLine(DecorationLines),
    TextDecorationColor(ColorValue),
    TextDecorationStyle(DecorationStyle),
    Visibility(Visibility),
    ObjectFit(ObjectFit),
    ObjectPosition((Length, Length)),
    ImageRendering(ImageRendering),
    /// `None` for `none`.
    ImageTint(Option<ColorValue>),
    /// `None` for `none`.
    BorderImageSource(Option<BgImage>),
    /// The cuts, and whether the middle is drawn (`fill`).
    BorderImageSlice([crate::border_image::Slice; 4], bool),
    BorderImageWidth([crate::border_image::ImageWidth; 4]),
    BorderImageOutset([crate::border_image::Outset; 4]),
    BorderImageRepeat([crate::border_image::ImageRepeat; 2]),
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
    /// A CSS-wide keyword on an unregistered custom property.
    CustomWide(Arc<str>, CssWide),
    /// A declaration whose value uses `var()`: parsed once the custom properties are known.
    Pending {
        name: &'static str,
        value: Arc<str>,
    },
}

/// A CSS-wide defaulting keyword. Sprig treats `revert` as `unset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CssWide {
    Inherit,
    Initial,
    Unset,
    Revert,
}

impl CssWide {
    pub fn parse(toks: &[Token<'_>]) -> Option<Self> {
        let mut i = Input::new(toks);
        let value = match lowercase(i.ident()?).as_str() {
            "inherit" => Self::Inherit,
            "initial" => Self::Initial,
            "unset" => Self::Unset,
            "revert" => Self::Revert,
            _ => return None,
        };
        i.at_end().then_some(value)
    }
}
