//! Sizing a box from its style and content, and grid columns its children share.

use super::*;

/// Lays out a box with no children: a text leaf, measured, or an empty element.
pub(crate) fn measure_box(
    leaves: &mut [Leaf],
    engine: &mut TextEngine,
    inputs: sprig_flow::LayoutInput,
    kind: Kind,
    style: &sprig_flow::Style,
    bands: &[sprig_text::Band],
) -> sprig_flow::LayoutOutput {
    let width_only =
        inputs.run_mode == sprig_flow::RunMode::ComputeSize && inputs.axis == sprig_flow::RequestedAxis::Horizontal;
    let measure = |known, avail| match kind {
        Kind::Text(leaf) | Kind::TextBox(_, leaf) => {
            leaves[leaf as usize].measure(engine, known, avail, width_only, bands)
        }
        _ => sprig_flow::Size::ZERO,
    };
    if let Kind::Text(_) = kind {
        debug_assert!(
            *style == sprig_flow::Style::DEFAULT,
            "a text leaf's style is the default"
        );
        return plain_leaf_layout(inputs, false, measure);
    }
    // A text box as plain as a text leaf (a number in a table, a label) is laid out as one, without resolving
    // what it doesn't have.
    match plain_style(style) {
        Some(collapsible) => plain_leaf_layout(inputs, collapsible, measure),
        None => sprig_flow::compute_leaf_layout(inputs, style, |_, _| 0.0, measure),
    }
}

/// The narrowest a leaf laid out at the width it was given (`inputs`) may be given and lay out alike but for its
/// width: as tall, with its text on the lines it's on now, which holds wherever the text still fits on one line
/// (or doesn't wrap). Infinity when that's not known: for a leaf other than text, or with a style that lays it
/// out by its width.
pub(crate) fn stretch_from(
    leaves: &mut [Leaf],
    engine: &mut TextEngine,
    inputs: &sprig_flow::LayoutInput,
    kind: Kind,
    style: &sprig_flow::Style,
) -> f32 {
    let (Some(width), Kind::Text(l) | Kind::TextBox(_, l)) = (inputs.known_dimensions.width, kind) else {
        return f32::INFINITY;
    };
    let across = match kind {
        Kind::Text(_) => 0.0,
        _ if plain_style(style).is_some() => 0.0,
        _ => match boxes::fixed_edges(style) {
            Some((_, across)) => across,
            None => return f32::INFINITY,
        },
    };
    let leaf = &mut leaves[l as usize];
    if !leaf.wrap {
        return across;
    }
    match leaf.fitting(engine, Some(width - across)) {
        // A hair over, so that the text fits wherever it's taken to hold.
        Some(p) => p.content_width + across + boxes::SAME,
        None => f32::INFINITY,
    }
}

/// Whether a box's style has nothing [`sprig_flow::compute_leaf_layout`] resolves: no padding, border, size, min or
/// max size or aspect ratio, and visible overflow, so it lays out as [`plain_leaf_layout`] has it. Then returns
/// whether it may be collapsed through: when it's a block in flow that doesn't contain its layout or paint.
pub(crate) fn plain_style(style: &sprig_flow::Style) -> Option<bool> {
    use sprig_flow::CoreStyle;
    let zero = sprig_flow::LengthPercentage::length(0.0);
    let auto = sprig_flow::Dimension::auto();
    let none = |r: &sprig_flow::Rect<sprig_flow::LengthPercentage>| [r.left, r.right, r.top, r.bottom] == [zero; 4];
    let auto_size = |s: &sprig_flow::Size<sprig_flow::Dimension>| [s.width, s.height] == [auto; 2];
    let auto = sprig_flow::LengthPercentageAuto::auto();
    let auto_limit = |s: &sprig_flow::Size<sprig_flow::LengthPercentageAuto>| [s.width, s.height] == [auto; 2];
    let plain = none(&style.padding)
        && none(&style.border)
        && auto_size(&style.size)
        && auto_limit(&style.min_size)
        && auto_limit(&style.max_size)
        && style.aspect_ratio.is_none()
        && style.overflow.x == sprig_flow::Overflow::Visible
        && style.overflow.y == sprig_flow::Overflow::Visible;
    plain.then(|| {
        style.is_block()
            && !style.position().is_out_of_flow()
            && !style.contain().establishes_independent_formatting_context()
    })
}

/// [`sprig_flow::compute_leaf_layout`] for a box with a plain style (see [`plain_style`]), as a text leaf's is: no
/// padding, border or size of its own, so it's as big as it's known to be, or else as it measures. A
/// `collapsible` one (a block) with no height is collapsed through; a text leaf, displayed as flex, never is.
pub(crate) fn plain_leaf_layout(
    inputs: sprig_flow::LayoutInput,
    collapsible: bool,
    measure: impl FnOnce(sprig_flow::Size<Option<f32>>, sprig_flow::Size<AvailableSpace>) -> sprig_flow::Size<f32>,
) -> sprig_flow::LayoutOutput {
    let known = inputs.known_dimensions;
    let compute = inputs.run_mode == sprig_flow::RunMode::ComputeSize;
    let kept_open = !collapsible || known.height.is_some_and(|h| h > 0.0);
    let mut measured_height = None;
    let (width, height) = match (known.width, known.height) {
        (Some(w), Some(h)) if compute && kept_open => (w, h),
        _ => {
            let avail = sprig_flow::Size {
                width: known
                    .width
                    .map_or(inputs.available_space.width, AvailableSpace::Definite),
                height: known
                    .height
                    .map_or(inputs.available_space.height, AvailableSpace::Definite),
            };
            let m = measure(if compute { known } else { sprig_flow::Size::NONE }, avail);
            measured_height = Some(m.height);
            (
                known.width.unwrap_or(m.width + 0.0),
                known.height.unwrap_or(m.height + 0.0).max(0.0),
            )
        }
    };
    let size = sprig_flow::Size {
        width: width.max(0.0),
        height: height.max(0.0),
    };
    sprig_flow::LayoutOutput {
        size,
        margins_can_collapse_through: !kept_open && size.height == 0.0 && measured_height == Some(0.0),
        ..sprig_flow::LayoutOutput::DEFAULT
    }
}

/// Whether a box is asked for its min- or max-content width: a grid item's contribution to its column.
pub(crate) fn intrinsic_width(input: &sprig_flow::LayoutInput) -> bool {
    input.run_mode == sprig_flow::RunMode::ComputeSize
        && input.axis == sprig_flow::RequestedAxis::Horizontal
        && input.known_dimensions.width.is_none()
        && matches!(
            input.available_space.width,
            AvailableSpace::MinContent | AvailableSpace::MaxContent
        )
}

/// How wide grid item `n`'s min- and max-content width may be without moving anything: its column's width, less
/// its margins, when the grid's columns are shared out whatever its items' widths, as long as each fits its
/// column (see [`shared_column`]).
pub(crate) fn grid_column(
    boxes: &Boxes,
    n: sprig_flow::NodeId,
    grids: &mut Vec<(sprig_flow::NodeId, Option<f32>)>,
) -> Option<f32> {
    let grid = boxes.parent(n)?;
    let width = match grids.iter().find(|g| g.0 == grid) {
        Some(g) => g.1,
        None => {
            let w = shared_column(boxes, grid);
            grids.push((grid, w));
            w
        }
    }?;
    let margin = boxes.layout(n).margin;
    Some(width - margin.left - margin.right)
}

/// How far apart a grid's columns may be, and how far from filling it, as their positions add up, to be taken as
/// its fr shares. (Were every column instead held this little wider than its share by its items, this is about
/// the most that taking them as shares could put one out.)
pub(crate) const COLUMN_SLACK: f32 = 0.01;

/// The width of each of `grid`'s columns, when the columns are shared out whatever its items' widths, as long as
/// each item's minimum contribution fits its column. That's so when the columns are all the same
/// `minmax(auto, Nfr)` (`1fr` and the like), the grid was always given the width it has, and every item spans one
/// column: then the columns take the fr share unless an item's minimum contribution is wider, so if they came
/// out equal and filled the grid, they took it, and do again with any contributions that fit.
pub(crate) fn shared_column(boxes: &Boxes, grid: sprig_flow::NodeId) -> Option<f32> {
    let style = boxes.style(grid);
    if style.display != sprig_flow::Display::Grid {
        return None;
    }
    let mut first = None;
    let mut shared = |t: &sprig_flow::TrackSizingFunction| {
        *first.get_or_insert(*t) == *t && t.min.is_auto() && t.max.is_fr() && t.max.into_raw().value() >= 1.0
    };
    for c in &style.grid_template_columns {
        let ok = match c {
            sprig_flow::GridTemplateComponent::Single(t) => shared(t),
            sprig_flow::GridTemplateComponent::Repeat(r) => {
                matches!(r.count, sprig_flow::RepetitionCount::Count(_)) && r.tracks.iter().all(&mut shared)
            }
        };
        if !ok {
            return None;
        }
    }
    let one_column = |p: &sprig_flow::Line<sprig_flow::GridPlacement>| {
        use sprig_flow::GridPlacement::{Auto, Line, Span};
        matches!(
            (&p.start, &p.end),
            (Auto | Line(_) | Span(1), Auto) | (Auto | Line(_), Span(1)) | (Auto, Line(_))
        )
    };
    let in_flow = |s: &sprig_flow::Style| !s.position.is_out_of_flow() && s.display != sprig_flow::Display::None;
    if !boxes
        .kids_of(grid)
        .iter()
        .map(|&k| boxes.style(k))
        .all(|s| !in_flow(s) || one_column(&s.grid_column))
    {
        return None;
    }
    // Laid out on the uniform path, whose columns are each the share it worked out.
    if let Some(width) = boxes.uniform_column(grid) {
        let l = boxes.layout(grid);
        return boxes
            .given_width(grid)
            .is_some_and(|w| w == l.size.width)
            .then_some(width);
    }
    let sprig_flow::DetailedLayoutInfo::Grid(info) = boxes.detailed(grid) else {
        return None;
    };
    let columns = &info.columns;
    if columns.negative_implicit_tracks != 0
        || columns.positive_implicit_tracks != 0
        || !columns.collapsed_tracks.is_empty()
    {
        return None;
    }
    let (start, end) = (columns.positions.first()?.start, columns.positions.last()?.end);
    let (mut narrowest, mut widest) = (f32::INFINITY, f32::NEG_INFINITY);
    for p in &columns.positions {
        narrowest = narrowest.min(p.end - p.start);
        widest = widest.max(p.end - p.start);
    }
    let l = boxes.layout(grid);
    let content =
        l.size.width - l.border.left - l.border.right - l.padding.left - l.padding.right - l.scrollbar_size.width;
    let given = boxes.given_width(grid).is_some_and(|w| w == l.size.width);
    (given && widest - narrowest <= COLUMN_SLACK && (end - start - content).abs() <= COLUMN_SLACK).then_some(narrowest)
}
