//! Box kinds and modes: display, box generation, position, box sizing, overflow, containment, direction.

use super::*;

/// Sets the layout used for the children of this node
///
/// The default values depends on on which feature flags are enabled. The order of precedence is: Flex, Grid, Block, None.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Display {
    /// The children will follow the block layout algorithm
    Block,
    /// The children will follow the block layout algorithm and establish a new block formatting context
    FlowRoot,
    /// The children will follow the flexbox layout algorithm
    Flex,
    /// The children will follow the CSS Grid layout algorithm
    Grid,
    /// The node is hidden, and it's children will also be hidden
    None,
}

impl Display {
    /// The default Display mode
    pub const DEFAULT: Display = Display::Flex;
}

impl Default for Display {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl core::fmt::Display for Display {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Display::None => write!(f, "NONE"),
            Display::Block => write!(f, "BLOCK"),
            Display::FlowRoot => write!(f, "FLOW-ROOT"),
            Display::Flex => write!(f, "FLEX"),
            Display::Grid => write!(f, "GRID"),
        }
    }
}

/// An abstracted version of the CSS `display` property where any value other than "none" is represented by "normal"
/// See: <https://www.w3.org/TR/css-display-3/#box-generation>
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum BoxGenerationMode {
    /// The node generates a box in the regular way
    Normal,
    /// The node and it's descendants generate no boxes (they are hidden)
    None,
}

impl BoxGenerationMode {
    /// The default of BoxGenerationMode
    pub const DEFAULT: BoxGenerationMode = BoxGenerationMode::Normal;
}

impl Default for BoxGenerationMode {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The positioning strategy for this item.
///
/// This controls both how the origin is determined for the [`Style::position`] field,
/// and whether or not the item will be controlled by flexbox's layout algorithm.
///
/// WARNING: this enum follows the behavior of [CSS's `position` property](https://developer.mozilla.org/en-US/docs/Web/CSS/position),
/// which can be unintuitive.
///
/// [`Position::Static`] is the default value, matching the default behavior in CSS.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum Position {
    /// The item is laid out in normal flow. `inset` has no effect on statically positioned items,
    /// and they do not act as a containing block for absolutely positioned descendants.
    #[default]
    Static,
    /// The item is laid out in normal flow, then the `inset` offset is applied as a correction factor.
    /// Offsets do not affect the position of any other items.
    /// Relatively positioned items act as a containing block for absolutely positioned descendants.
    Relative,
    /// The item is taken out of normal flow and positioned relative to its closest positioned ancestor
    /// (its containing block), if any. Otherwise, it is placed relative to the root.
    /// No space is created for the item in the page layout, and its size will not be altered.
    ///
    /// WARNING: to opt-out of layouting entirely, you must use [`Display::None`] instead on your [`Style`] object.
    Absolute,
    /// The item is taken out of normal flow and positioned relative to the root (viewport),
    /// unless an ancestor overrides containing-block behavior (e.g. via transforms in a full CSS implementation).
    Fixed,
    /// The item is laid out in normal flow exactly like a statically positioned item: `inset` is *not* applied
    /// as an offset (in CSS, sticky insets are scroll thresholds, which Taffy has no knowledge of; applying the
    /// sticky offset is the responsibility of the caller once it knows the scroll position).
    /// Like `Relative`, a sticky item acts as a containing block for absolutely positioned descendants.
    Sticky,
}

impl Position {
    /// Returns true if this position takes the item out of normal flow (`Absolute` or `Fixed`)
    #[inline(always)]
    pub fn is_out_of_flow(self) -> bool {
        matches!(self, Position::Absolute | Position::Fixed)
    }

    /// Returns true if this position causes the item to act as a containing block
    /// for absolutely positioned descendants (any value other than `Static`)
    #[inline(always)]
    pub fn is_positioned(self) -> bool {
        !matches!(self, Position::Static)
    }
}

/// Which out-of-flow positions a node establishes a containing block for.
///
/// Returned by [`CoreStyle::is_containing_block`].
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct ContainingBlockClaims {
    /// Whether the node is the containing block for `position: absolute` boxes
    pub absolute: bool,
    /// Whether the node is the containing block for `position: fixed` boxes
    pub fixed: bool,
}

impl ContainingBlockClaims {
    /// Claims nothing
    pub const NONE: Self = Self {
        absolute: false,
        fixed: false,
    };
    /// Claims every out-of-flow box (the initial containing block)
    pub const ALL: Self = Self {
        absolute: true,
        fixed: true,
    };

    /// Whether the node is the containing block for a box with the given `position`
    #[inline(always)]
    pub fn for_position(self, position: Position) -> bool {
        match position {
            Position::Absolute => self.absolute,
            Position::Fixed => self.fixed,
            _ => false,
        }
    }
}

/// Specifies whether size styles for this node are assigned to the node's "content box" or "border box"
///
/// - The "content box" is the node's inner size excluding padding, border and margin
/// - The "border box" is the node's outer size including padding and border (but still excluding margin)
///
/// This property modifies the application of the following styles:
///
///   - `size`
///   - `min_size`
///   - `max_size`
///   - `flex_basis`
///
/// See <https://developer.mozilla.org/en-US/docs/Web/CSS/box-sizing>
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum BoxSizing {
    /// Size styles such size, min_size, max_size specify the box's "border box" (the size excluding margin but including padding/border)
    #[default]
    BorderBox,
    /// Size styles such size, min_size, max_size specify the box's "content box" (the size excluding padding/border/margin)
    ContentBox,
}

/// How children overflowing their container should affect layout
///
/// In CSS the primary effect of this property is to control whether contents of a parent container that overflow that container should
/// be displayed anyway, be clipped, or trigger the container to become a scroll container. However it also has secondary effects on layout,
/// the main ones being:
///
///   - The automatic minimum size Flexbox/CSS Grid items with non-`Visible` overflow is `0` rather than being content based
///   - `Overflow::Scroll` nodes have space in the layout reserved for a scrollbar (width controlled by the `scrollbar_width` property)
///
/// In Taffy, we only implement the layout related secondary effects as we are not concerned with drawing/painting. The amount of space reserved for
/// a scrollbar is controlled by the `scrollbar_width` property. If this is `0` then `Scroll` behaves identically to `Hidden`.
///
/// <https://developer.mozilla.org/en-US/docs/Web/CSS/overflow>
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum Overflow {
    /// The automatic minimum size of this node as a flexbox/grid item should be based on the size of its content.
    /// Content that overflows this node *should* contribute to the scroll region of its parent.
    #[default]
    Visible,
    /// The automatic minimum size of this node as a flexbox/grid item should be based on the size of its content.
    /// Content that overflows this node should *not* contribute to the scroll region of its parent.
    Clip,
    /// The automatic minimum size of this node as a flexbox/grid item should be `0`.
    /// Content that overflows this node should *not* contribute to the scroll region of its parent.
    Hidden,
    /// The automatic minimum size of this node as a flexbox/grid item should be `0`. Additionally, space should be reserved
    /// for a scrollbar. The amount of space reserved is controlled by the `scrollbar_width` property.
    /// Content that overflows this node should *not* contribute to the scroll region of its parent.
    Scroll,
}

impl Overflow {
    /// Returns true for overflow modes that contain their contents (`Overflow::Hidden`, `Overflow::Scroll`, `Overflow::Auto`)
    /// or else false for overflow modes that allow their contains to spill (`Overflow::Visible`).
    #[inline(always)]
    pub fn is_scroll_container(self) -> bool {
        match self {
            Self::Visible | Self::Clip => false,
            Self::Hidden | Self::Scroll => true,
        }
    }

    /// Returns `Some(0.0)` if the overflow mode would cause the automatic minimum size of a Flexbox or CSS Grid item
    /// to be `0`. Else returns None.
    #[inline(always)]
    pub(crate) fn maybe_into_automatic_min_size(self) -> Option<f32> {
        match self.is_scroll_container() {
            true => Some(0.0),
            false => None,
        }
    }
}

/// The layout-affecting parts of the CSS `contain` property.
///
/// Containment limits the ways in which a box's contents can affect layout outside of the box
/// (and vice versa). Taffy implements the layout-relevant containment types:
///
///   - [`Contain::LAYOUT`]: the box establishes an independent formatting context, and is treated
///     as having no baseline for baseline-alignment purposes (layout containment).
///   - [`Contain::PAINT`]: the box establishes an independent formatting context. Paint
///     containment's other effects (clipping, containing absolutely-positioned descendants,
///     stacking context) are outside of Taffy's scope.
///
/// The `style` containment type has no effect on layout and is therefore not represented
/// (it is accepted and ignored when parsing). Size and inline-size containment are not
/// currently implemented.
///
/// <https://developer.mozilla.org/en-US/docs/Web/CSS/contain>
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub struct Contain(u8);

impl Contain {
    /// No containment (the default)
    pub const NONE: Contain = Contain(0);
    /// Layout containment: the box establishes an independent formatting context and is treated
    /// as having no baseline for baseline-alignment purposes.
    /// <https://drafts.csswg.org/css-contain-2/#containment-layout>
    pub const LAYOUT: Contain = Contain(1 << 0);
    /// Paint containment: the box establishes an independent formatting context. Its other
    /// effects don't affect layout.
    /// <https://drafts.csswg.org/css-contain-2/#containment-paint>
    pub const PAINT: Contain = Contain(1 << 1);
    /// Not containment, but one of its effects without the rest: the box is the containing block for every
    /// out-of-flow descendant, `absolute` and `fixed`, as a transform or a filter makes it
    /// (<https://drafts.csswg.org/css-transforms-1/#containing-block-for-all-descendants>). Layout and paint
    /// containment do this too.
    pub const POSITIONED: Contain = Contain(1 << 2);
    /// The containment implied by `contain: content` (`layout paint`, ignoring style containment)
    pub const CONTENT: Contain = Contain(Contain::LAYOUT.0 | Contain::PAINT.0);

    /// The default containment (no containment)
    pub const DEFAULT: Contain = Contain::NONE;

    /// Returns whether `self` contains all of the containment types in `other`
    #[inline(always)]
    pub const fn contains(self, other: Contain) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns whether `self` contains any of the containment types in `other`
    #[inline(always)]
    pub const fn intersects(self, other: Contain) -> bool {
        self.0 & other.0 != 0
    }

    /// Returns the union of the containment types in `self` and `other`
    #[inline(always)]
    pub const fn union(self, other: Contain) -> Contain {
        Contain(self.0 | other.0)
    }

    /// Whether this containment causes the box to establish an independent formatting context
    /// (both layout and paint containment do)
    #[inline(always)]
    pub const fn establishes_independent_formatting_context(self) -> bool {
        self.intersects(Contain::LAYOUT.union(Contain::PAINT))
    }

    /// Whether this containment suppresses the box's baseline for baseline-alignment purposes
    /// (layout containment does, paint containment does not)
    #[inline(always)]
    pub const fn suppresses_baseline(self) -> bool {
        self.contains(Contain::LAYOUT)
    }

    /// Whether this containment prevents the box's overflowing content from contributing to an
    /// ancestor's scrollable overflow region (layout containment treats such overflow as ink
    /// overflow; paint containment clips it)
    #[inline(always)]
    pub const fn contains_scrollable_overflow(self) -> bool {
        self.intersects(Contain::LAYOUT.union(Contain::PAINT))
    }
}

impl core::ops::BitOr for Contain {
    type Output = Contain;
    #[inline(always)]
    fn bitor(self, rhs: Contain) -> Contain {
        self.union(rhs)
    }
}

impl core::ops::BitOrAssign for Contain {
    #[inline(always)]
    fn bitor_assign(&mut self, rhs: Contain) {
        *self = self.union(rhs);
    }
}

/// Sets the direction of text, table and grid columns, and horizontal overflow.
/// <https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Properties/direction>
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum Direction {
    #[default]
    /// Left-to-right
    Ltr,
    /// Right-to-left
    Rtl,
}

impl Direction {
    /// Returns true if the direction is right-to-left
    #[inline]
    pub fn is_rtl(&self) -> bool {
        matches!(self, Direction::Rtl)
    }
}
