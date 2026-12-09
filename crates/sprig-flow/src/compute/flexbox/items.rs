//! The algorithm's set-up: its constants, the flex items, the space they have and their base sizes.

use super::*;

/// Compute the layout of a flex container with no children. Equivalent to running the remainder of
/// [`compute_preliminary`] with zero flex items, without generating items or lines.
pub(crate) fn compute_empty_container_layout(
    tree: &mut impl LayoutFlexboxContainer,
    inputs: LayoutInput,
    mut constants: AlgoConstants,
) -> LayoutOutput {
    let LayoutInput {
        known_dimensions,
        available_space,
        run_mode,
        ..
    } = inputs;
    let dir = constants.dir;

    let available_space = determine_available_space(known_dimensions, available_space, &constants);

    if let Some(inner_main_size) = constants.node_inner_size.main(dir) {
        let outer_main_size = inner_main_size + constants.content_box_inset.main_axis_sum(dir);
        constants.inner_container_size.set_main(dir, inner_main_size);
        constants.container_size.set_main(dir, outer_main_size);
    } else {
        determine_container_main_size(tree, available_space, &mut [], &mut constants);
    }

    if run_mode == RunMode::ComputeSize && dir.main_axis_is_requested_axis(inputs.axis) {
        let size = Size::ZERO.with_main(dir, constants.container_size.main(dir));
        return LayoutOutput::from_outer_size(size);
    }

    let _ = determine_container_cross_size(&[], known_dimensions, &mut constants);

    // With no children there are no out-of-flow candidates, so the positioning area's value is
    // never read. It still has to be `Some`: that is what makes `compute_oof_layout` clear a
    // stale hoisted-children list from a run in which the container still had descendants.
    let mut output = LayoutOutput::from_outer_size(constants.container_size);
    output.oof_positioning_area = Some(OofPositioningArea {
        size: Size::ZERO,
        offset: Point::ZERO,
    });
    output
}

/// Resolve the `normal` alignment keyword, which behaves as `stretch` for flex items.
/// <https://www.w3.org/TR/css-align-3/#align-flex>
#[inline(always)]
pub(crate) fn resolve_normal_alignment(alignment: AlignItems) -> AlignItems {
    match alignment.keyword {
        AlignItemsKeyword::Normal => AlignItems::STRETCH,
        _ => alignment,
    }
}

/// Compute constants that can be reused during the flexbox algorithm.
#[inline]
pub(crate) fn compute_constants(
    tree: &impl LayoutFlexboxContainer,
    style: impl FlexboxContainerStyle,
    known_dimensions: Size<Option<f32>>,
    known_dimensions_are_definite: Size<bool>,
    parent_size: Size<Option<f32>>,
) -> AlgoConstants {
    let dir = style.flex_direction();
    let is_row = dir.is_row();
    let is_column = dir.is_column();
    let flex_wrap = style.flex_wrap();
    let is_wrap = flex_wrap.is_multi_line();
    let is_wrap_reverse = flex_wrap.is_reverse();
    let is_balance = flex_wrap.is_balance();
    let line_count = if is_wrap {
        Some(style.flex_line_count().max(1))
    } else {
        None
    };

    let aspect_ratio = style.aspect_ratio();
    let padding = style
        .padding()
        .resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let border = style
        .border()
        .resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let padding_border_sum = padding.sum_axes() + border.sum_axes();
    let box_sizing_adjustment = if style.box_sizing() == BoxSizing::ContentBox {
        padding_border_sum
    } else {
        Size::ZERO
    };

    // `normal` behaves as `stretch` for flex items. This is resolved once here so that
    // items with an `align_self` of `None`, which defer to this value, are also resolved.
    let align_items = resolve_normal_alignment(style.align_items());
    // `normal` behaves as `stretch` for flex containers. In the main axis `stretch` behaves as
    // `flex-start`, so a `normal` justify-content is resolved straight to `flex-start`.
    // <https://www.w3.org/TR/css-align-3/#distribution-flex>
    let align_content = match style.align_content() {
        AlignContent {
            keyword: AlignContentKeyword::Normal,
            ..
        } => AlignContent::STRETCH,
        align_content => align_content,
    };
    let justify_content = match style.justify_content() {
        JustifyContent {
            keyword: AlignContentKeyword::Normal,
            ..
        } => JustifyContent::FLEX_START,
        justify_content => justify_content,
    };
    let layout_direction = style.direction();

    // Scrollbar gutters are reserved when the `overflow` property is set to `Overflow::Scroll`.
    // However, the axis are switched (transposed) because a node that scrolls vertically needs
    // *horizontal* space to be reserved for a scrollbar
    let scrollbar_gutter = style.overflow().transpose().map(|overflow| match overflow {
        Overflow::Scroll => style.scrollbar_width(),
        _ => 0.0,
    });
    let mut content_box_inset = padding + border;
    content_box_inset.bottom += scrollbar_gutter.y;

    match layout_direction {
        Direction::Ltr => content_box_inset.right += scrollbar_gutter.x,
        Direction::Rtl => content_box_inset.left += scrollbar_gutter.x,
    };

    let padding_box_inset = border
        + Rect {
            left: if layout_direction.is_rtl() {
                scrollbar_gutter.x
            } else {
                0.0
            },
            right: if layout_direction.is_rtl() {
                0.0
            } else {
                scrollbar_gutter.x
            },
            top: 0.0,
            bottom: scrollbar_gutter.y,
        };

    let node_outer_size = known_dimensions;
    let node_inner_size = node_outer_size.maybe_sub(content_box_inset.sum_axes());
    let known_main_size_is_definite = known_dimensions_are_definite.main(dir);
    let has_definite_main_size = known_main_size_is_definite && known_dimensions.main(dir).is_some();
    let known_cross_size_is_definite = known_dimensions_are_definite.cross(dir);
    let has_definite_cross_size = known_cross_size_is_definite && known_dimensions.cross(dir).is_some();
    let gap = style
        .gap()
        .resolve_or_zero(node_inner_size.or(Size::zero()), |val, basis| tree.calc(val, basis));

    let container_size = Size::zero();
    let inner_container_size = Size::zero();

    AlgoConstants {
        dir,
        layout_direction,
        is_row,
        is_column,
        is_wrap,
        is_wrap_reverse,
        is_balance,
        line_count,
        min_size: style
            .min_size()
            .maybe_resolve(parent_size, |val, basis| tree.calc(val, basis))
            .maybe_apply_aspect_ratio(aspect_ratio)
            .maybe_add(box_sizing_adjustment),
        max_size: style
            .max_size()
            .maybe_resolve(parent_size, |val, basis| tree.calc(val, basis))
            .maybe_apply_aspect_ratio(aspect_ratio)
            .maybe_add(box_sizing_adjustment),
        gap,
        content_box_inset,
        padding_box_inset,
        scrollbar_gutter,
        align_items,
        align_content,
        justify_content,
        node_outer_size,
        node_inner_size,
        known_main_size_is_definite,
        known_cross_size_is_definite,
        has_definite_main_size,
        has_definite_cross_size,
        container_size,
        inner_container_size,
    }
}

/// Resolve a `position: relative` item's inset to a single offset in the container's flex axes,
/// accounting for flex direction and writing direction.
pub(crate) fn resolve_relative_inset(inset: Rect<Option<f32>>, constants: &AlgoConstants) -> Size<f32> {
    let direction = constants.dir;
    let is_rtl_row = direction.is_row() && constants.layout_direction.is_rtl();
    let is_rtl_column = direction.is_column() && constants.layout_direction.is_rtl();
    let main = if is_rtl_row {
        inset
            .main_end(direction)
            .or(inset.main_start(direction).map(|pos| -pos))
            .unwrap_or(0.0)
    } else {
        inset
            .main_start(direction)
            .or(inset.main_end(direction).map(|pos| -pos))
            .unwrap_or(0.0)
    };
    let cross = if is_rtl_column {
        inset
            .cross_end(direction)
            .map(|pos| -pos)
            .or(inset.cross_start(direction))
            .unwrap_or(0.0)
    } else {
        inset
            .cross_start(direction)
            .or(inset.cross_end(direction).map(|pos| -pos))
            .unwrap_or(0.0)
    };
    let mut out = Size::ZERO;
    out.set_main(direction, main);
    out.set_cross(direction, cross);
    out
}

/// Generate anonymous flex items.
///
/// # [9.1. Initial Setup](https://www.w3.org/TR/css-flexbox-1/#box-manip)
///
/// - [**Generate anonymous flex items**](https://www.w3.org/TR/css-flexbox-1/#algo-anon-box) as described in [§4 Flex Items](https://www.w3.org/TR/css-flexbox-1/#flex-items).
#[inline]
pub(crate) fn generate_anonymous_flex_items(
    tree: &impl LayoutFlexboxContainer,
    node: NodeId,
    constants: &AlgoConstants,
    flex_items: &mut Vec<FlexItem>,
) {
    // Percentage sizes of items resolve against the container's inner size, but only if that size
    // is definite. A known main size which is derived from the container's own content is treated
    // as indefinite here.
    let mut percent_resolution_size = constants.node_inner_size;
    if !constants.known_main_size_is_definite {
        percent_resolution_size.set_main(constants.dir, None);
    }
    if !constants.known_cross_size_is_definite {
        percent_resolution_size.set_cross(constants.dir, None);
    }

    // Room for every child, once (some may not generate an item); a pooled vector usually has it already.
    flex_items.reserve(tree.child_count(node));
    tree.child_ids(node)
        .enumerate()
        .map(|(index, child)| (index, child, tree.get_flexbox_child_style(child)))
        .filter(|(_, _, style)| !style.position().is_out_of_flow())
        .filter(|(_, _, style)| style.box_generation_mode() != BoxGenerationMode::None)
        .map(|(index, child, child_style)| {
            let aspect_ratio = child_style.aspect_ratio();
            let padding = child_style
                .padding()
                .resolve_or_zero(constants.node_inner_size.width, |val, basis| tree.calc(val, basis));
            let border = child_style
                .border()
                .resolve_or_zero(constants.node_inner_size.width, |val, basis| tree.calc(val, basis));
            let box_sizing_adjustment = if child_style.box_sizing() == BoxSizing::ContentBox {
                (padding + border).sum_axes()
            } else {
                Size::ZERO
            };
            FlexItem {
                node: child,
                order: index as u32,
                size: child_style
                    .size()
                    .maybe_resolve(percent_resolution_size, |val, basis| tree.calc(val, basis))
                    .maybe_apply_aspect_ratio(aspect_ratio)
                    .maybe_add(box_sizing_adjustment),
                size_style: child_style.size(),
                min_size: child_style
                    .min_size()
                    .maybe_resolve(percent_resolution_size, |val, basis| tree.calc(val, basis))
                    .maybe_add(box_sizing_adjustment),
                max_size: child_style
                    .max_size()
                    .maybe_resolve(percent_resolution_size, |val, basis| tree.calc(val, basis))
                    .maybe_add(box_sizing_adjustment),
                aspect_ratio,

                relative_inset: if child_style.position() == Position::Relative {
                    let inset = child_style.inset().zip_size(constants.node_inner_size, |p, s| {
                        p.maybe_resolve(s, |val, basis| tree.calc(val, basis))
                    });
                    resolve_relative_inset(inset, constants)
                } else {
                    Size::ZERO
                },
                margin: child_style
                    .margin()
                    .resolve_or_zero(constants.node_inner_size.width, |val, basis| tree.calc(val, basis)),
                margin_is_auto: child_style.margin().map(LengthPercentageAuto::is_auto),
                padding,
                border,
                align_self: resolve_normal_alignment(child_style.align_self().unwrap_or(constants.align_items))
                    .resolve_self_relative(child_style.direction(), constants.layout_direction, constants.is_column),
                overflow: child_style.overflow(),
                scrollbar_width: child_style.scrollbar_width(),
                flex_grow: child_style.flex_grow(),
                flex_shrink: child_style.flex_shrink(),
                flex_basis_is_definite: false,
                flex_basis: 0.0,
                inner_flex_basis: 0.0,
                violation: 0.0,
                frozen: false,

                resolved_minimum_main_size: 0.0,
                hypothetical_inner_size: Size::zero(),
                hypothetical_outer_size: Size::zero(),
                target_size: Size::zero(),
                outer_target_size: Size::zero(),
                content_flex_fraction: 0.0,

                baseline: 0.0,

                offset_main: 0.0,
                offset_cross: 0.0,

                oof_candidates: OofCandidates::NONE,
            }
        })
        .for_each(|item| flex_items.push(item));
}

/// Determine the available main and cross space for the flex items.
///
/// # [9.2. Line Length Determination](https://www.w3.org/TR/css-flexbox-1/#line-sizing)
///
/// - [**Determine the available main and cross space for the flex items**](https://www.w3.org/TR/css-flexbox-1/#algo-available).
///
/// For each dimension, if that dimension of the flex container’s content box is a definite size, use that;
/// if that dimension of the flex container is being sized under a min or max-content constraint, the available space in that dimension is that constraint;
/// otherwise, subtract the flex container’s margin, border, and padding from the space available to the flex container in that dimension and use that value.
/// **This might result in an infinite value**.
///
/// Note: the flex container's margins have already been subtracted from `outer_available_space` by its parent.
#[inline]
#[must_use]
pub(crate) fn determine_available_space(
    known_dimensions: Size<Option<f32>>,
    outer_available_space: Size<AvailableSpace>,
    constants: &AlgoConstants,
) -> Size<AvailableSpace> {
    // Note: min/max/preferred size styles have already been applied to known_dimensions in the `compute` function above
    let width = match known_dimensions.width {
        Some(node_width) => {
            AvailableSpace::Definite((node_width - constants.content_box_inset.horizontal_axis_sum()).max(0.0))
        }
        None => outer_available_space
            .width
            .maybe_sub(constants.content_box_inset.horizontal_axis_sum())
            .maybe_max(0.0),
    };

    let height = match known_dimensions.height {
        Some(node_height) => {
            AvailableSpace::Definite((node_height - constants.content_box_inset.vertical_axis_sum()).max(0.0))
        }
        None => outer_available_space
            .height
            .maybe_sub(constants.content_box_inset.vertical_axis_sum())
            .maybe_max(0.0),
    };

    Size { width, height }
}

/// Determine the flex base size and hypothetical main size of each item.
///
/// # [9.2. Line Length Determination](https://www.w3.org/TR/css-flexbox-1/#line-sizing)
///
/// - [**Determine the flex base size and hypothetical main size of each item:**](https://www.w3.org/TR/css-flexbox-1/#algo-main-item)
///
///     - A. If the item has a definite used flex basis, that’s the flex base size.
///
///     - B. If the flex item has ...
///
///         - an intrinsic aspect ratio,
///         - a used flex basis of content, and
///         - a definite cross size,
///
///       then the flex base size is calculated from its inner cross size and the flex item’s intrinsic aspect ratio.
///
///     - C. If the used flex basis is content or depends on its available space, and the flex container is being sized under a min-content
///       or max-content constraint (e.g. when performing automatic table layout \[CSS21\]), size the item under that constraint.
///       The flex base size is the item’s resulting main size.
///
///     - E. Otherwise, size the item into the available space using its used flex basis in place of its main size, treating a value of content as max-content.
///       If a cross size is needed to determine the main size (e.g. when the flex item’s main size is in its block axis) and the flex item’s cross size is auto and not definite,
///       in this calculation use fit-content as the flex item’s cross size. The flex base size is the item’s resulting main size.
///
///   When determining the flex base size, the item’s min and max main sizes are ignored (no clamping occurs).
///   Furthermore, the sizing calculations that floor the content box size at zero when applying box-sizing are also ignored.
///   (For example, an item with a specified size of zero, positive padding, and box-sizing: border-box will have an outer flex base size of zero—and hence a negative inner flex base size.)
#[inline]
pub(crate) fn determine_flex_base_size(
    tree: &mut impl LayoutFlexboxContainer,
    constants: &AlgoConstants,
    available_space: Size<AvailableSpace>,
    flex_items: &mut [FlexItem],
) {
    let dir = constants.dir;

    for child in flex_items.iter_mut() {
        let child_style = tree.get_flexbox_child_style(child.node);

        // Parent size for child sizing
        let cross_axis_parent_size = constants.node_inner_size.cross(dir);
        let child_parent_size = Size::from_cross(dir, cross_axis_parent_size);

        // Available space for child sizing (excluding the child's margins)
        // Min/max sizes transferred through the aspect ratio are taken into account here
        // https://github.com/w3c/csswg-drafts/issues/10997
        let transferred_min_size = child.min_size.maybe_apply_aspect_ratio(child.aspect_ratio);
        let transferred_max_size = child.max_size.maybe_apply_aspect_ratio(child.aspect_ratio);
        let child_min_cross = transferred_min_size.cross(dir);
        let child_max_cross = transferred_max_size.cross(dir);

        // Clamp available space by min- and max- size
        let cross_axis_available_space: AvailableSpace = match available_space.cross(dir) {
            AvailableSpace::Definite(val) => AvailableSpace::Definite(
                (constants.divided_cross_space(cross_axis_parent_size.unwrap_or(val))
                    - child.margin.cross_axis_sum(dir))
                .max(0.0)
                .maybe_clamp(child_min_cross, child_max_cross),
            ),
            AvailableSpace::MinContent => match child_min_cross {
                Some(min) => AvailableSpace::Definite(min),
                None => AvailableSpace::MinContent,
            },
            AvailableSpace::MaxContent => match child_max_cross {
                Some(max) => AvailableSpace::Definite(max),
                None => AvailableSpace::MaxContent,
            },
        };

        // Known dimensions for child sizing
        let mut child_cross_size_is_definite = child.size.cross(dir).is_some();
        let child_known_dimensions = {
            let mut ckd = child.size.with_main(dir, None);
            // Clamp the definite cross size by the cross min/max sizes so that sizes
            // transferred through an intrinsic aspect ratio (e.g. for replaced elements)
            // are based on the used cross size.
            ckd.set_cross(
                dir,
                ckd.cross(dir)
                    .maybe_clamp(transferred_min_size.cross(dir), transferred_max_size.cross(dir)),
            );
            if child.align_self == AlignSelf::STRETCH
                && !child.margin_is_auto.cross_start(constants.dir)
                && !child.margin_is_auto.cross_end(constants.dir)
                && ckd.cross(dir).is_none()
            {
                ckd.set_cross(dir, cross_axis_available_space.into_option());
                // The cross size of a stretched item is definite if the container has a definite
                // cross size (https://www.w3.org/TR/css-flexbox-1/#definite-sizes)
                child_cross_size_is_definite =
                    !constants.is_wrap && constants.has_definite_cross_size && cross_axis_parent_size.is_some();
            }
            ckd
        };

        let box_sizing_adjustment = child.box_sizing_adjustment(&child_style).main(dir);
        // Percentage flex basis values resolve against the container's inner main size, but only
        // if that size is definite. A known main size which is derived from the container's own
        // content is treated as indefinite here.
        let percent_resolution_main_size = if constants.known_main_size_is_definite {
            constants.node_inner_size.main(dir)
        } else {
            None
        };
        let flex_basis_style = child_style.flex_basis();
        let flex_basis = flex_basis_style
            .maybe_resolve(percent_resolution_main_size, |val, basis| tree.calc(val, basis))
            .maybe_add(box_sizing_adjustment);

        drop(child_style);

        child.flex_basis = 'flex_basis: {
            // A. If the item has a definite used flex basis, that’s the flex base size.

            // B. If the flex item has an intrinsic aspect ratio,
            //    a used flex basis of content, and a definite cross size,
            //    then the flex base size is calculated from its inner
            //    cross size and the flex item’s intrinsic aspect ratio.

            let main_size = child.size.main(dir);
            let main_stretch_size = percent_resolution_main_size
                .maybe_sub(child.margin.main_axis_sum(dir))
                .maybe_max(0.0);

            // A flex basis that is a sizing keyword (min-content, max-content, fit-content,
            // fit-content(...), stretch) is used in place of the main size property: `stretch`
            // resolves to an exact (definite) size while the other keywords determine the
            // available space constraint the item is measured under. A keyword that cannot be
            // resolved in the current context behaves as `content`.
            let keyword_main_available_space = if flex_basis_style.is_content() {
                // A flex basis of `content` indicates an automatic size based on the item's
                // content: the item is measured (ignoring its main size property) under the
                // default constraint below
                None
            } else if flex_basis_style.is_sizing_keyword() {
                match resolve_sizing_keyword(
                    flex_basis_style,
                    main_stretch_size,
                    percent_resolution_main_size,
                    |val, basis| tree.calc(val, basis),
                ) {
                    Some(SizingKeywordResolution::Exact(size)) => {
                        child.flex_basis_is_definite = true;
                        break 'flex_basis size;
                    }
                    Some(SizingKeywordResolution::Measure(available)) => Some(available),
                    None => None,
                }
            } else {
                if let Some(flex_basis) = flex_basis.or(main_size.filter(|_| flex_basis_style.is_auto())) {
                    child.flex_basis_is_definite = true;
                    break 'flex_basis flex_basis;
                };

                // A main size that is a sizing keyword either resolves to an exact size or
                // determines the available space constraint the item is measured under
                if flex_basis_style.is_auto() {
                    match resolve_sizing_keyword(
                        child.size_style.main(dir),
                        main_stretch_size,
                        percent_resolution_main_size,
                        |val, basis| tree.calc(val, basis),
                    ) {
                        Some(SizingKeywordResolution::Exact(size)) => {
                            child.flex_basis_is_definite = true;
                            break 'flex_basis size;
                        }
                        Some(SizingKeywordResolution::Measure(available)) => Some(available),
                        None => None,
                    }
                } else {
                    None
                }
            };

            // C. If the used flex basis is content or depends on its available space,
            //    and the flex container is being sized under a min-content or max-content
            //    constraint (e.g. when performing automatic table layout [CSS21]),
            //    size the item under that constraint. The flex base size is the item’s
            //    resulting main size.

            // This is covered by the implementation of E below, which passes the available_space constraint
            // through to the child size computation. It may need a separate implementation if/when D is implemented.

            // D. Otherwise, if the used flex basis is content or depends on its
            //    available space, the available main size is infinite, and the flex item’s
            //    inline axis is parallel to the main axis, lay the item out using the rules
            //    for a box in an orthogonal flow [CSS3-WRITING-MODES]. The flex base size
            //    is the item’s max-content main size.

            // TODO if/when vertical writing modes are supported

            // If the item has an aspect ratio and a definite cross size then the flex base size
            // is calculated by transferring that cross size through the aspect ratio (case B
            // above), and is therefore definite.
            if child_cross_size_is_definite
                && let (Some(ratio), Some(cross)) = (child.aspect_ratio, child_known_dimensions.cross(dir))
            {
                child.flex_basis_is_definite = true;
                break 'flex_basis if dir.is_row() { cross * ratio } else { cross / ratio };
            }

            // E. Otherwise, size the item into the available space using its used flex basis
            //    in place of its main size, treating a value of content as max-content.
            //    If a cross size is needed to determine the main size (e.g. when the
            //    flex item’s main size is in its block axis) and the flex item’s cross size
            //    is auto and not definite, in this calculation use fit-content as the
            //    flex item’s cross size. The flex base size is the item’s resulting main size.

            let child_available_space = Size::MAX_CONTENT
                .with_main(
                    dir,
                    keyword_main_available_space.unwrap_or(
                        // Map AvailableSpace::Definite to AvailableSpace::MaxContent
                        if available_space.main(dir) == AvailableSpace::MinContent {
                            AvailableSpace::MinContent
                        } else {
                            AvailableSpace::MaxContent
                        },
                    ),
                )
                .with_cross(dir, cross_axis_available_space);

            debug_log!("COMPUTE CHILD BASE SIZE:");
            break 'flex_basis tree.measure_child_size(
                child.node,
                child_known_dimensions,
                child_parent_size,
                child_available_space,
                SizingMode::ContentSize,
                dir.main_axis(),
                Line::FALSE,
            );
        };

        // Floor flex-basis by the padding_border_sum (floors inner_flex_basis at zero)
        // This seems to be in violation of the spec which explicitly states that the content box should not be floored at zero
        // (like it usually is) when calculating the flex-basis. But including this matches both Chrome and Firefox's behaviour.
        //
        // TODO: resolve spec violation
        // Spec: https://www.w3.org/TR/css-flexbox-1/#intrinsic-item-contributions
        // Spec: https://www.w3.org/TR/css-flexbox-1/#change-2016-max-contribution
        let padding_border_sum = child.padding.main_axis_sum(constants.dir) + child.border.main_axis_sum(constants.dir);
        child.flex_basis = child.flex_basis.max(padding_border_sum);

        // The hypothetical main size is the item’s flex base size clamped according to its
        // used min and max main sizes (and flooring the content box size at zero).

        child.inner_flex_basis = child.flex_basis - padding_border_sum;

        let padding_border_axes_sums = (child.padding + child.border).sum_axes().map(Some);

        // Note that it is important that the `parent_size` parameter in the main axis is not set for this
        // function call as it used for resolving percentages, and percentage size in an axis should not contribute
        // to a min-content contribution in that same axis. However the `parent_size` and `available_space` *should*
        // be set to their usual values in the cross axis so that wrapping content can wrap correctly.
        //
        // See https://drafts.csswg.org/css-sizing-3/#min-percentage-contribution
        let style_min_main_size = child
            .min_size
            .or(child.overflow.map(Overflow::maybe_into_automatic_min_size).into())
            .main(dir);

        child.resolved_minimum_main_size = style_min_main_size.unwrap_or_else(|| {
            let min_content_main_size = {
                let child_available_space = Size::MIN_CONTENT.with_cross(dir, cross_axis_available_space);

                debug_log!("COMPUTE CHILD MIN SIZE:");
                tree.measure_child_size(
                    child.node,
                    child_known_dimensions,
                    child_parent_size,
                    child_available_space,
                    SizingMode::ContentSize,
                    dir.main_axis(),
                    Line::FALSE,
                )
            };

            // 4.5. Automatic Minimum Size of Flex Items
            // https://www.w3.org/TR/css-flexbox-1/#min-size-auto
            let clamped_min_content_size = min_content_main_size
                .maybe_min(child.size.main(dir))
                .maybe_min(transferred_max_size.main(dir));
            clamped_min_content_size.maybe_max(padding_border_axes_sums.main(dir))
        });

        // Sizes transferred through the aspect ratio clamp the hypothetical main size,
        // but do not participate in resolving flexible lengths or clamping the final size.
        // https://github.com/w3c/csswg-drafts/issues/10997
        let hypothetical_inner_min_main = child
            .resolved_minimum_main_size
            .maybe_max(transferred_min_size.main(constants.dir))
            .maybe_max(padding_border_axes_sums.main(constants.dir));
        let hypothetical_inner_size = child.flex_basis.maybe_clamp(
            Some(hypothetical_inner_min_main),
            transferred_max_size.main(constants.dir),
        );
        let hypothetical_outer_size = hypothetical_inner_size + child.margin.main_axis_sum(constants.dir);

        child
            .hypothetical_inner_size
            .set_main(constants.dir, hypothetical_inner_size);
        child
            .hypothetical_outer_size
            .set_main(constants.dir, hypothetical_outer_size);
    }
}
