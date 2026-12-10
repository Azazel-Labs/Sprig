//! A typed representation of [CSS style properties](https://css-tricks.com/snippets/css/a-guide-to-flexbox/) in Rust. Used as input to layout computation.
mod alignment;
mod available_space;
mod compact_length;
mod dimension;

mod block;
mod flex;
mod float;
mod grid;
mod kinds;
mod record;

pub use kinds::*;
pub use record::*;

pub use self::alignment::{
    AlignContent, AlignContentKeyword, AlignItems, AlignItemsKeyword, AlignSelf, AlignmentSafety, JustifyContent,
    JustifyItems, JustifySelf,
};
pub use self::available_space::AvailableSpace;
pub use self::compact_length::{CalcHandle, CompactLength};
pub use self::dimension::{
    Dimension, ExpandedDimension, ExpandedLengthPercentage, ExpandedLengthPercentageAuto, LengthPercentage,
    LengthPercentageAuto,
};
use crate::sys::DefaultCheapStr;

pub use self::block::{BlockContainerStyle, BlockItemStyle, TextAlign};
pub use self::flex::{FlexDirection, FlexWrap, FlexboxContainerStyle, FlexboxItemStyle};
pub use self::float::{Clear, Float, FloatDirection};
pub use self::grid::{
    ExpandedMaxTrackSizingFunction, ExpandedMinTrackSizingFunction, GenericGridPlacement, GenericGridTemplateComponent,
    GenericRepetition, GridAutoFlow, GridAutoTracks, GridContainerStyle, GridItemStyle, GridPlacement,
    GridTemplateComponent, GridTemplateRepetition, GridTemplateTracks, MaxTrackSizingFunction, MinTrackSizingFunction,
    RepetitionCount, TrackSizingFunction,
};
pub(crate) use self::grid::{GridAreaAxis, GridAreaEnd};
pub use self::grid::{GridTemplateArea, GridTemplateAreas, NamedGridLine, TemplateLineNames};
pub(crate) use self::grid::{NonNamedGridPlacement, OriginZeroGridPlacement};

use crate::geometry::{Point, Rect, Size};
use crate::style_helpers::TaffyAuto as _;
use core::fmt::Debug;

use crate::geometry::Line;
use crate::util::sys::GridTrackVec;

use crate::sys::String;

/// Trait that represents a cheaply clonable string. If you're unsure what to use here
/// consider `Arc<str>` or `string_cache::Atom`.
pub trait CheapCloneStr:
    AsRef<str> + for<'a> From<&'a str> + From<String> + PartialEq + Eq + Clone + Default + Debug + 'static
{
}
impl<T> CheapCloneStr for T where
    T: AsRef<str> + for<'a> From<&'a str> + From<String> + PartialEq + Eq + Clone + Default + Debug + 'static
{
}

/// The core set of styles that are shared between all CSS layout nodes
///
/// Note that all methods come with a default implementation which simply returns the default value for that style property
/// but this is a just a convenience to save on boilerplate for styles that your implementation doesn't support. You will need
/// to override the default implementation for each style property that your style type actually supports.
pub trait CoreStyle {
    /// The type of custom identifiers used to identify named grid lines and areas
    type CustomIdent: CheapCloneStr;

    /// Which box generation mode should be used
    #[inline(always)]
    fn box_generation_mode(&self) -> BoxGenerationMode {
        BoxGenerationMode::DEFAULT
    }
    /// Is block layout?
    ///
    /// This should only return `true` for `display: block`, and NOT for `display: flow-root`.
    /// Flow-root boxes establish a new block formatting context and must not be treated as
    /// being part of their parent's block formatting context (which is what this method controls).
    #[inline(always)]
    fn is_block(&self) -> bool {
        false
    }
    /// Is it a compressible replaced element: a replaced element (image, video, canvas, ...) or a
    /// form control with an intrinsic size (`input`, `select`, `textarea`, `meter`, ...)?
    /// Such boxes resolve an `auto` width to their intrinsic size rather than being stretched by
    /// block layout, and have a zero min-content contribution in grid layout.
    /// <https://drafts.csswg.org/css-sizing-3/#compressible>
    #[inline(always)]
    fn is_compressible_replaced(&self) -> bool {
        false
    }
    /// Is it a replaced element (image, video, canvas, ...)? Unlike other compressible replaced
    /// elements (form controls), an `auto`-sized replaced element is not stretched between its
    /// insets under `normal` alignment.
    /// <https://html.spec.whatwg.org/multipage/rendering.html#replaced-elements>
    #[inline(always)]
    fn is_replaced(&self) -> bool {
        false
    }
    /// Which box do size styles apply to
    #[inline(always)]
    fn box_sizing(&self) -> BoxSizing {
        BoxSizing::BorderBox
    }

    /// The direction of text, table and grid columns, and horizontal overflow.
    #[inline(always)]
    fn direction(&self) -> Direction {
        Direction::Ltr
    }

    // Overflow properties
    /// How children overflowing their container should affect layout
    #[inline(always)]
    fn overflow(&self) -> Point<Overflow> {
        Style::<Self::CustomIdent>::DEFAULT.overflow
    }
    /// How much space (in points) should be reserved for the scrollbars of `Overflow::Scroll` and `Overflow::Auto` nodes.
    #[inline(always)]
    fn scrollbar_width(&self) -> f32 {
        0.0
    }

    // Position properties
    /// What should the `position` value of this struct use as a base offset?
    #[inline(always)]
    fn position(&self) -> Position {
        Style::<Self::CustomIdent>::DEFAULT.position
    }
    /// How should the position of this element be tweaked relative to the layout defined?
    #[inline(always)]
    fn inset(&self) -> Rect<LengthPercentageAuto> {
        Style::<Self::CustomIdent>::DEFAULT.inset
    }
    /// Which out-of-flow (`absolute`/`fixed`) descendants this node establishes the containing block for.
    ///
    /// This is the single policy point for containing-block establishment: it decides both which
    /// out-of-flow boxes a node claims and lays out, and (for grid containers) whether the static
    /// position of an out-of-flow child is derived from its grid area.
    ///
    /// The default matches plain CSS positioning: a node is the containing block for `absolute` boxes
    /// when its own `position` is not `static`, and never for `fixed` boxes (which are claimed by the
    /// root). Implementations may override this so that other style properties (such as `transform`,
    /// `filter` or `will-change` in a full CSS implementation) establish a containing block.
    #[inline(always)]
    fn is_containing_block(&self) -> ContainingBlockClaims {
        ContainingBlockClaims {
            absolute: self.position().is_positioned(),
            fixed: false,
        }
    }

    // Size properies
    /// Sets the initial size of the item
    #[inline(always)]
    fn size(&self) -> Size<Dimension> {
        Style::<Self::CustomIdent>::DEFAULT.size
    }
    /// Controls the minimum size of the item
    #[inline(always)]
    fn min_size(&self) -> Size<LengthPercentageAuto> {
        Style::<Self::CustomIdent>::DEFAULT.min_size
    }
    /// Controls the maximum size of the item
    #[inline(always)]
    fn max_size(&self) -> Size<LengthPercentageAuto> {
        Style::<Self::CustomIdent>::DEFAULT.max_size
    }
    /// Sets the preferred aspect ratio for the item
    /// The ratio is calculated as width divided by height.
    #[inline(always)]
    fn aspect_ratio(&self) -> Option<f32> {
        Style::<Self::CustomIdent>::DEFAULT.aspect_ratio
    }

    // Spacing Properties
    /// How large should the margin be on each side?
    #[inline(always)]
    fn margin(&self) -> Rect<LengthPercentageAuto> {
        Style::<Self::CustomIdent>::DEFAULT.margin
    }
    /// How large should the padding be on each side?
    #[inline(always)]
    fn padding(&self) -> Rect<LengthPercentage> {
        Style::<Self::CustomIdent>::DEFAULT.padding
    }
    /// How large should the border be on each side?
    #[inline(always)]
    fn border(&self) -> Rect<LengthPercentage> {
        Style::<Self::CustomIdent>::DEFAULT.border
    }

    /// The layout-affecting parts of the CSS `contain` property that apply to this node
    #[inline(always)]
    fn contain(&self) -> Contain {
        Contain::NONE
    }
}

/// The styles of an out-of-flow (`position: absolute` / `position: fixed`) box that are read by
/// its containing block's out-of-flow positioning pass
pub trait OofItemStyle: CoreStyle {
    /// How the box is aligned in the block axis of its inset-modified containing block
    /// (`align-self`). `None` corresponds to `normal`/`auto`.
    #[inline(always)]
    fn align_self(&self) -> Option<AlignSelf> {
        None
    }
    /// How the box is aligned in the inline axis of its inset-modified containing block
    /// (`justify-self`). `None` corresponds to `normal`/`auto`.
    #[inline(always)]
    fn justify_self(&self) -> Option<AlignSelf> {
        None
    }
    /// Whether the box is a table wrapper box. A `normal` self-alignment does not stretch
    /// tables to fill their inset-modified containing block.
    #[inline(always)]
    fn is_table(&self) -> bool {
        false
    }
    /// Defines which row in the grid the box should start and end at, when the box's containing
    /// block is a grid container
    #[inline(always)]
    fn grid_row(&self) -> Line<GridPlacement<Self::CustomIdent>> {
        Default::default()
    }
    /// Defines which column in the grid the box should start and end at, when the box's
    /// containing block is a grid container
    #[inline(always)]
    fn grid_column(&self) -> Line<GridPlacement<Self::CustomIdent>> {
        Default::default()
    }
}

#[cfg(test)]
mod tests;
