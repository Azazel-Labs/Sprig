//! Marking boxes dirty, computing a layout, and the view sprig-flow lays boxes out through.

use super::*;

impl Boxes {
    pub(crate) fn layout(&self, n: NodeId) -> &Layout {
        &self.layouts[index(n)]
    }

    /// Drops what was measured of `n` and the boxes holding it, up to the first that has a fixed size (see
    /// [`fixed_size`]), which [`Boxes::compute`] lays out again on its own.
    pub(crate) fn mark_dirty(&mut self, n: NodeId) {
        // Boxes already emptied have had their ancestors emptied too, up to the first of a fixed size, which is
        // to be laid out again; but for a leaf that took new answers (see [`Boxes::answered`]): its own box may
        // be empty when the boxes holding it aren't.
        let mut next = Some(n);
        let mut first = true;
        while let Some(n) = next {
            self.forget_asked(index(n));
            self.unstretch(index(n));
            self.nodes[index(n)].widths = Widths::None;
            // While there are floats a block in another's formatting context isn't cached (see
            // [`View::child_layout`]), so an empty one says nothing of the boxes holding it.
            if matches!(self.clear_cache(index(n)), sprig_flow::ClearState::AlreadyEmpty)
                && !first
                && self.floaters == 0
            {
                break;
            }
            let node = &self.nodes[index(n)];
            // `n` itself changed, maybe in how it's placed: only a box it's in can be laid out on its own.
            if !first && node.input != NONE && fixed_size(&self.styles[self.style_of[index(n)] as usize]) {
                self.relayout.push(n);
                break;
            }
            first = false;
            next = node.parent;
        }
    }

    /// Drops what was measured of every box holding `n`.
    pub(crate) fn mark_holders_dirty(&mut self, n: NodeId) {
        let mut next = self.nodes[index(n)].parent;
        while let Some(n) = next {
            self.forget_asked(index(n));
            self.unstretch(index(n));
            let node = &mut self.nodes[index(n)];
            node.widths = Widths::None;
            let parent = node.parent;
            self.clear_cache(index(n));
            next = parent;
        }
    }

    /// Starts or stops keeping the boxes [`Boxes::compute`] lays out differently (see [`Boxes::changed`]); starting
    /// forgets those kept before.
    pub(crate) fn track_changes(&mut self, on: bool) {
        self.track = on;
        if on {
            self.changed.clear();
            self.margin_moved = false;
        }
    }

    /// Whether a box laid out differently while changes were tracked has another bottom margin.
    pub(crate) fn margin_moved(&self) -> bool {
        self.margin_moved
    }

    /// The boxes laid out somewhere else or at another size while changes were tracked, in no order, maybe more
    /// than once.
    pub(crate) fn changed(&self) -> &[NodeId] {
        &self.changed
    }

    /// Lays out the tree under `root` in `avail`, measuring leaves with `measure`.
    pub(crate) fn compute<M>(&mut self, root: NodeId, avail: Size<AvailableSpace>, measure: M)
    where
        M: Measure,
    {
        let mut view = View { boxes: self, measure };
        sprig_flow::compute_root_layout(&mut view, root, avail);
        // Lay the boxes of a fixed size that changed inside out again on their own, as they were last laid out,
        // unless that was just done. One that comes out a different size after all (its style changed too) has
        // the boxes holding it laid out again.
        let mut relayout = std::mem::take(&mut view.boxes.relayout);
        let mut again = false;
        for &n in &relayout {
            let input = match view.node(n).input {
                NONE => continue,
                i => view.boxes.inputs[i as usize],
            };
            if view.boxes.cached(index(n), &input).is_some() {
                continue;
            }
            let size = view.boxes.layouts[index(n)].size;
            let out = view.child_layout(n, input, None);
            if out.size != size || !out.oof_candidates.is_empty() {
                view.boxes.mark_holders_dirty(n);
                again = true;
            } else {
                #[cfg(test)]
                {
                    view.boxes.alone += 1;
                }
            }
        }
        relayout.clear();
        view.boxes.relayout = relayout;
        if again {
            sprig_flow::compute_root_layout(&mut view, root, avail);
        }
    }
}

/// A text leaf as block layout sees it: block-level text in its container's formatting context, so the floats
/// there narrow its lines (its own style, the default, is a flex container's).
static BLOCK_TEXT: std::sync::LazyLock<Style> = std::sync::LazyLock::new(|| Style {
    display: sprig_flow::Display::Block,
    ..Style::DEFAULT
});

/// What lays out the leaves' text, for [`View`].
pub(crate) trait Measure {
    /// Leaf `kind`'s layout from `inputs`, and the narrowest width it lays out alike at but for its width (see
    /// `sizing::stretch_from`).
    /// Beside floats, `bands` are where they narrow its lines (see [`View::float_bands`]).
    fn leaf(
        &mut self,
        inputs: LayoutInput,
        kind: Kind,
        style: &Style,
        bands: &[sprig_text::Band],
    ) -> (LayoutOutput, f32);

    /// The size of leaf `kind`'s text, given its content box's `known` size and the room it has (`avail`), with
    /// its inline boxes `boxes` in it (in the text's order). Only its width when `width_only`.
    fn text(
        &mut self,
        kind: Kind,
        boxes: &[sprig_text::InlineBox],
        known: Size<Option<f32>>,
        avail: Size<AvailableSpace>,
        width_only: bool,
    ) -> Size<f32>;

    /// Where leaf `kind`'s text laid out `width` wide with inline boxes `boxes` puts them: each one's left edge and
    /// the baseline it sits on, from its content box's top left, in the text's order, into `out`.
    fn places(&mut self, kind: Kind, boxes: &[sprig_text::InlineBox], width: f32, out: &mut Vec<Point<f32>>);

    /// The first and last baselines of leaf `kind`'s text laid out `width` wide, from its content box's top; `None`
    /// for a leaf with no lines.
    fn baselines(&mut self, kind: Kind, width: f32) -> Option<(f32, f32)>;

    /// The shares of its ascent and of its descent leaf `kind`'s inline box `i` (in the text's order) is raised by
    /// for its height: see [`crate::RunAlign::ascent`].
    fn box_align(&mut self, kind: Kind, i: usize) -> (f32, f32);
}

/// The tree with the measure function, as sprig-flow sees it.
pub(crate) struct View<'a, M> {
    pub(crate) boxes: &'a mut Boxes,
    pub(crate) measure: M,
}

impl<M> View<'_, M>
where
    M: Measure,
{
    pub(crate) fn node(&self, n: NodeId) -> &Node {
        &self.boxes.nodes[index(n)]
    }

    pub(crate) fn child_layout(
        &mut self,
        n: NodeId,
        mut inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        if inputs.run_mode == RunMode::PerformHiddenLayout {
            return sprig_flow::compute_hidden_layout(self, n);
        }
        // Block layout never reads the height it has room for (its children get the room they would under any):
        // questions to a block that differ only there are one question to sprig-flow's cache. A grid asks its items
        // under a min-content height and a max-content one.
        if matches!(
            self.boxes.style_at(n).display,
            sprig_flow::Display::Block | sprig_flow::Display::FlowRoot
        ) && self.node(n).len > 0
        {
            inputs.available_space.height = AvailableSpace::MaxContent;
        }
        if inputs.run_mode == RunMode::PerformLayout {
            self.boxes.keep_input(n, inputs);
        }
        // A leaf with inline boxes is laid out with them, which are its children.
        if self.node(n).len > 0 && matches!(self.boxes.nodes[index(n)].kind, Kind::Text(_) | Kind::TextBox(..)) {
            return sprig_flow::compute_cached_layout(self, n, inputs, |tree, n, inputs| tree.inline_layout(n, inputs));
        }
        // A leaf asked its width alone answers only that (see `Leaf::measure`), which sprig-flow's cache would give
        // for its size: it's answered afresh, as its records have it.
        if inputs.run_mode == RunMode::ComputeSize
            && inputs.axis == sprig_flow::RequestedAxis::Horizontal
            && self.node(n).len == 0
            && self.boxes.style_at(n).display != sprig_flow::Display::None
        {
            self.boxes.nodes[index(n)].widths.see(inputs.known_dimensions.width);
            let kind = self.boxes.nodes[index(n)].kind;
            let (output, _) = self.measure.leaf(inputs, kind, self.boxes.style_at(n), &[]);
            self.boxes.record(index(n), inputs, &output);
            return output;
        }
        // A block in another's formatting context is laid out by the floats placed before it, and places its own
        // floats there: neither is in what its cache keeps, so while there are floats it's laid out afresh.
        if block_ctx.is_some()
            && self.boxes.floaters > 0
            && self.boxes.style_at(n).display == sprig_flow::Display::Block
            && self.node(n).len > 0
        {
            return self.uncached_layout(n, inputs, block_ctx);
        }
        // A leaf is answered afresh too, past sprig-flow's cache: what it measures is kept by its text (see
        // `Leaf::measure`), and the answer is quickly made from that, so the leaves, most boxes on most pages, take
        // no cache (see `Node::cache`).
        if self.node(n).len == 0 && self.boxes.style_at(n).display != sprig_flow::Display::None {
            return self.uncached_layout(n, inputs, block_ctx);
        }
        sprig_flow::compute_cached_layout(self, n, inputs, |tree, n, inputs| {
            tree.uncached_layout(n, inputs, block_ctx)
        })
    }

    /// Lays `n` out from `inputs`, past sprig-flow's cache.
    pub(crate) fn uncached_layout(
        &mut self,
        n: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        // A block in a formatting context of its own may be laid out at another width from its elastic record.
        let own_context = block_ctx.is_none();
        self.boxes.nodes[index(n)].widths.see(inputs.known_dimensions.width);
        let mut output = match (self.boxes.style_at(n).display, self.node(n).len > 0) {
            (sprig_flow::Display::None, _) => sprig_flow::compute_hidden_layout(self, n),
            (sprig_flow::Display::Block, true) => {
                match own_context.then(|| self.boxes.stretched(n, &inputs)).flatten() {
                    Some(output) => output,
                    None => {
                        let output = sprig_flow::compute_block_layout(self, n, inputs, block_ctx);
                        if inputs.run_mode == RunMode::PerformLayout {
                            self.boxes.elastic(n, &inputs, &output);
                        }
                        output
                    }
                }
            }
            (sprig_flow::Display::FlowRoot, true) => sprig_flow::compute_block_layout(self, n, inputs, None),
            (sprig_flow::Display::Flex, true) => sprig_flow::compute_flexbox_layout(self, n, inputs),
            (sprig_flow::Display::Grid, true) => match self.uniform_grid(n, inputs) {
                Some(output) => output,
                None => sprig_flow::compute_grid_layout(self, n, inputs),
            },
            (_, false) => {
                let kind = self.boxes.nodes[index(n)].kind;
                let mut bands = std::mem::take(&mut self.boxes.bands);
                bands.clear();
                if let Some(ctx) = block_ctx
                    && self.boxes.floaters > 0
                {
                    self.float_bands(n, &inputs, ctx, &mut bands);
                }
                let (output, from) = self.measure.leaf(inputs, kind, self.boxes.style_at(n), &bands);
                self.boxes.bands = bands;
                self.boxes.record(index(n), inputs, &output);
                if inputs.run_mode == RunMode::PerformLayout {
                    self.boxes.nodes[index(n)].stretch_from = from;
                }
                output
            }
        };
        if inputs.run_mode == RunMode::PerformLayout {
            sprig_flow::compute_oof_layout(self, n, &mut output);
        }
        output
    }
}

impl<M> View<'_, M>
where
    M: Measure,
{
    /// Where the floats in leaf `n`'s block formatting context (`ctx`, its own block's) narrow its lines, from
    /// its content box's top left, into `out`.
    fn float_bands(&self, n: NodeId, inputs: &LayoutInput, ctx: &BlockContext<'_>, out: &mut Vec<sprig_text::Band>) {
        let style = self.boxes.style_at(n);
        let calc = |v, b| self.boxes.resolve_calc(v, b);
        let padding = sprig_flow::ResolveOrZero::resolve_or_zero(style.padding, inputs.parent_size, calc);
        let border = sprig_flow::ResolveOrZero::resolve_or_zero(style.border, inputs.parent_size, calc);
        let content = sprig_flow::FloatInsets::new(padding.left + border.left, padding.right + border.right);
        let mut floats = Vec::new();
        ctx.float_bands(padding.top + border.top, content, &mut floats);
        out.extend(floats.iter().map(|f| sprig_text::Band {
            top: f.top,
            bottom: f.bottom,
            left: f.left,
            right: f.right,
        }));
    }

    /// Lays out a grid of the shape most are, as sprig-flow would, without sprig-flow's bookkeeping for every shape a grid
    /// can take: columns all the same (see [`uniform_columns`]), at the width it's given, and rows made as items
    /// fill them, each as tall as its tallest item, of items that take their place and size from the grid (see
    /// [`uniform_container`] and [`uniform_item`]). `None` for any other grid, or when sprig-flow would size a track
    /// some other way than this does: an item too wide for its fr share, or one of another height under a
    /// min-content than a max-content height. The numbers come out as sprig-flow's do, worked out in the same order.
    pub(crate) fn uniform_grid(&mut self, n: NodeId, inputs: LayoutInput) -> Option<LayoutOutput> {
        if self.boxes.plain_grid
            || (inputs.known_dimensions.height.is_some() && inputs.run_mode == RunMode::ComputeSize)
            || (inputs.run_mode == RunMode::ComputeSize && inputs.axis == sprig_flow::RequestedAxis::Horizontal)
        {
            return None;
        }
        let mut tracks = std::mem::take(&mut self.boxes.tracks);
        let mut edges = std::mem::take(&mut self.boxes.edges);
        let mut once = std::mem::take(&mut self.boxes.once);
        let output = self.uniform_grid_in(n, inputs, &mut tracks, &mut edges, &mut once);
        self.boxes.tracks = tracks;
        self.boxes.edges = edges;
        self.boxes.once = once;
        output
    }

    /// Whether grid item `k` lays out alike at its column's width with its height left to its content and with
    /// that height given: a block (whose layout never reads the height it has room for) with nothing in it whose
    /// size or place is a percentage of its height, and no floats about. Laid out the first way as its row is
    /// sized, it needn't be again when that's the row's height.
    pub(crate) fn alike_unstretched(&self, k: NodeId) -> bool {
        let s = self.boxes.style_at(k);
        if self.boxes.floaters > 0
            || !matches!(s.display, sprig_flow::Display::Block | sprig_flow::Display::FlowRoot)
            || self.node(k).len == 0
        {
            return false;
        }
        let fixed = |raw: CompactLength| matches!(tag(raw), LENGTH | AUTO);
        self.boxes.kids_of(k).iter().all(|&c| {
            let cs = self.boxes.style_at(c);
            let leaf = self.node(c).len == 0;
            cs.display == sprig_flow::Display::None
                || ((leaf || cs.display == sprig_flow::Display::Block)
                    && fixed(cs.size.height.into_raw())
                    && fixed(cs.min_size.height.into_raw())
                    && fixed(cs.max_size.height.into_raw())
                    && fixed(cs.inset.top.into_raw())
                    && fixed(cs.inset.bottom.into_raw()))
        })
    }

    pub(crate) fn uniform_grid_in(
        &mut self,
        n: NodeId,
        inputs: LayoutInput,
        tracks: &mut Vec<f32>,
        edges: &mut Vec<[f32; 2]>,
        once: &mut Vec<Option<Once>>,
    ) -> Option<LayoutOutput> {
        use sprig_flow::{Line, Point, Rect, RequestedAxis, ResolveOrZero, SizingMode};
        let width = inputs.known_dimensions.width?;
        let style = self.boxes.style_at(n);
        let (columns, count) = uniform_columns(style)?;
        if !uniform_container(style) {
            return None;
        }
        let calc = |v, basis| self.boxes.resolve_calc(v, basis);
        let padding: Rect<f32> = style.padding.resolve_or_zero(inputs.parent_size.width, calc);
        let border: Rect<f32> = style.border.resolve_or_zero(inputs.parent_size.width, calc);
        let (column_gap, row_gap) = (pixels(style.gap.width)?, pixels(style.gap.height)?);
        let baseline_hidden = style.contain.suppresses_baseline();
        let len = self.node(n).len as usize;
        if len == 0
            || !self
                .boxes
                .kids_of(n)
                .iter()
                .all(|&k| uniform_item(self.boxes.style_at(k)))
        {
            return None;
        }
        let inset = padding + border;
        let pb = inset.sum_axes();
        let outer_width = width.max(pb.width);
        let inner = outer_width - inset.horizontal_axis_sum();
        let kid = |view: &Self, i: usize| view.boxes.kids_of(n)[i];
        let definite = Size {
            width: true,
            height: true,
        };

        // The columns: a fr share each, as long as every item's minimum contribution (its min-content width, for
        // these items) fits in it, and leaves room over.
        let column = match columns {
            Columns::Px(w) => w,
            Columns::Fr(factor) => {
                tracks.clear();
                tracks.resize(count, 0.0);
                for i in 0..len {
                    let input = LayoutInput {
                        run_mode: RunMode::ComputeSize,
                        sizing_mode: SizingMode::InherentSize,
                        axis: RequestedAxis::Horizontal,
                        known_dimensions: Size::NONE,
                        known_dimensions_are_definite: definite,
                        parent_size: Size::NONE,
                        available_space: Size {
                            width: AvailableSpace::MinContent,
                            height: AvailableSpace::MinContent,
                        },
                        vertical_margins_are_collapsible: Line::FALSE,
                    };
                    let least = self.compute_child_layout(kid(self, i), input).size.width;
                    let t = &mut tracks[i % count];
                    *t = t.max(least);
                }
                // The tracks in order, with the gutters (none at the edges).
                let (mut used, mut gutters, mut factors) = (0.0f32, 0.0f32, 0.0f32);
                for (c, &base) in tracks.iter().enumerate() {
                    if c > 0 {
                        used += column_gap;
                        gutters += column_gap;
                    }
                    used += base;
                    factors += factor;
                }
                if inner - used <= 0.0 {
                    return None;
                }
                let share = factor * ((inner - gutters) / factors.max(1.0));
                if tracks.iter().any(|&base| share < base) {
                    return None;
                }
                share
            }
        };

        // Where the tracks go, from the start of the content box.
        edges.clear();
        let mut x = padding.left + border.left;
        for c in 0..count {
            if c > 0 {
                x += column_gap;
            }
            let left = x;
            x += column;
            edges.push([left, x]);
        }

        // The rows: each as tall as its tallest item at the column width, the same under a min-content height as
        // a max-content one. Laying the grid out, an item that lays out alike with its height given (see
        // [`View::alike_unstretched`]) is laid out here, at the width it's placed at (the column's, but for
        // rounding), rather than measured.
        let rows = len.div_ceil(count);
        tracks.clear();
        once.clear();
        once.resize(len, None);
        let perform = inputs.run_mode == RunMode::PerformLayout;
        for r in 0..rows {
            let (mut least, mut most) = (0.0f32, 0.0f32);
            for i in r * count..len.min((r + 1) * count) {
                let k = kid(self, i);
                let item = self.boxes.style_at(k);
                let calc = |v, basis| self.boxes.resolve_calc(v, basis);
                let item_pb = (item.padding.resolve_or_zero(Some(column), calc)
                    + item.border.resolve_or_zero(Some(column), calc))
                .sum_axes();
                let mut input = LayoutInput {
                    run_mode: RunMode::ComputeSize,
                    sizing_mode: SizingMode::InherentSize,
                    axis: RequestedAxis::Vertical,
                    known_dimensions: Size {
                        width: Some(column.max(0.0).max(item_pb.width)),
                        height: None,
                    },
                    known_dimensions_are_definite: definite,
                    parent_size: Size {
                        width: Some(column),
                        height: None,
                    },
                    available_space: Size {
                        width: AvailableSpace::Definite(column.max(0.0)),
                        height: AvailableSpace::MinContent,
                    },
                    vertical_margins_are_collapsible: Line::FALSE,
                };
                if perform && self.alike_unstretched(k) {
                    let [left, right] = edges[i % count];
                    let width = right - left;
                    input.run_mode = RunMode::PerformLayout;
                    input.axis = RequestedAxis::Both;
                    input.known_dimensions.width = Some(width.max(0.0).max(item_pb.width));
                    input.parent_size.width = Some(width);
                    input.available_space.width = AvailableSpace::Definite(width.max(0.0));
                    let output = self.compute_child_layout(k, input);
                    let height = output.size.height;
                    once[i] = Some(Once {
                        height,
                        baseline: output.baselines.first,
                        in_flow: output.oof_candidates.is_empty(),
                    });
                    (least, most) = (least.max(height), most.max(height));
                    continue;
                }
                least = least.max(self.compute_child_layout(k, input).size.height);
                input.available_space.height = AvailableSpace::MaxContent;
                most = most.max(self.compute_child_layout(k, input).size.height);
            }
            if least != most.max(least) {
                return None;
            }
            tracks.push(least);
        }
        let mut sum = 0.0f32;
        for (r, &h) in tracks.iter().enumerate() {
            if r > 0 {
                sum += row_gap;
            }
            sum += h;
        }
        let size = Size {
            width: outer_width,
            height: (sum + inset.vertical_axis_sum()).max(pb.height),
        };
        if inputs.run_mode == RunMode::ComputeSize {
            return Some(LayoutOutput::from_outer_size(size));
        }
        // A height it's given (as a flex item's final size is) leaves the rows as they are only when it's the one
        // they make; with room over, sprig-flow stretches them.
        if inputs.known_dimensions.height.is_some_and(|h| h != size.height) {
            return None;
        }

        let mut y = padding.top + border.top;
        let mut baseline = None;
        for (r, &h) in tracks.iter().enumerate() {
            if r > 0 {
                y += row_gap;
            }
            let top = y;
            y += h;
            for i in r * count..len.min((r + 1) * count) {
                let k = kid(self, i);
                let [left, right] = edges[i % count];
                let area = Size {
                    width: right - left,
                    height: y - top,
                };
                let item = self.boxes.style_at(k);
                let calc = |v, basis| self.boxes.resolve_calc(v, basis);
                let item_padding: Rect<f32> = item.padding.resolve_or_zero(Some(area.width), calc);
                let item_border: Rect<f32> = item.border.resolve_or_zero(Some(area.width), calc);
                let item_pb = (item_padding + item_border).sum_axes();
                let item_size = Size {
                    width: area.width.max(0.0).max(item_pb.width),
                    height: area.height.max(0.0).max(item_pb.height),
                };
                // Laid out already as its row was sized, at the height it's given.
                if let Some(o) = once[i].filter(|o| o.height == item_size.height) {
                    if !o.in_flow {
                        return None;
                    }
                    let mut layout = Layout::with_order(i as u32);
                    layout.location = Point { x: left, y: top };
                    layout.size = item_size;
                    layout.padding = item_padding;
                    layout.border = item_border;
                    self.set_unrounded_layout(k, &layout);
                    if i == 0 && !baseline_hidden {
                        baseline = Some(top + o.baseline.unwrap_or(item_size.height));
                    }
                    continue;
                }
                let input = LayoutInput {
                    run_mode: RunMode::PerformLayout,
                    sizing_mode: SizingMode::InherentSize,
                    axis: RequestedAxis::Both,
                    known_dimensions: item_size.map(Some),
                    known_dimensions_are_definite: definite,
                    parent_size: area.map(Some),
                    available_space: Size {
                        width: AvailableSpace::Definite(area.width.max(0.0)),
                        height: AvailableSpace::Definite(area.height.max(0.0)),
                    },
                    vertical_margins_are_collapsible: Line::FALSE,
                };
                let output = self.compute_child_layout(k, input);
                // What's positioned inside goes up through the grid, which sprig-flow's own layout passes on.
                if !output.oof_candidates.is_empty() {
                    return None;
                }
                let mut layout = Layout::with_order(i as u32);
                layout.location = Point { x: left, y: top };
                layout.size = item_size;
                layout.padding = item_padding;
                layout.border = item_border;
                self.set_unrounded_layout(k, &layout);
                if i == 0 && !baseline_hidden {
                    baseline = Some(top + output.baselines.first.unwrap_or(item_size.height));
                }
            }
        }
        self.boxes.nodes[index(n)].uniform = match columns {
            Columns::Fr(_) => Uniform::Shares(column),
            Columns::Px(_) => Uniform::Fixed,
        };
        #[cfg(test)]
        {
            self.boxes.uniform_grids += 1;
        }
        let mut output = LayoutOutput::from_outer_size(size);
        output.baselines = Baselines::from_first(baseline);
        output.oof_positioning_area = Some(sprig_flow::OofPositioningArea {
            size: Size {
                width: size.width - border.horizontal_axis_sum(),
                height: size.height - border.vertical_axis_sum(),
            },
            offset: Point {
                x: border.left,
                y: border.top,
            },
        });
        Some(output)
    }
}

impl<M> TraversePartialTree for View<'_, M>
where
    M: Measure,
{
    type ChildIter<'a>
        = std::iter::Copied<std::slice::Iter<'a, NodeId>>
    where
        Self: 'a;

    fn child_ids(&self, parent: NodeId) -> Self::ChildIter<'_> {
        self.boxes.kids_of(parent).iter().copied()
    }

    fn child_count(&self, parent: NodeId) -> usize {
        self.node(parent).len as usize
    }

    fn get_child_id(&self, parent: NodeId, i: usize) -> NodeId {
        self.boxes.kids_of(parent)[i]
    }
}

impl<M> TraverseTree for View<'_, M> where M: Measure {}

impl<M> LayoutPartialTree for View<'_, M>
where
    M: Measure,
{
    type CoreContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type CustomIdent = String;

    fn get_core_container_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn resolve_calc_value(&self, val: sprig_flow::CalcHandle, basis: f32) -> f32 {
        self.boxes.resolve_calc(val, basis)
    }

    fn set_unrounded_layout(&mut self, n: NodeId, layout: &Layout) {
        let old = &mut self.boxes.layouts[index(n)];
        if self.boxes.track && *old != *layout {
            self.boxes.changed.push(n);
            self.boxes.margin_moved |= old.margin.bottom != layout.margin.bottom;
        }
        *old = *layout;
    }

    fn compute_child_layout(&mut self, n: NodeId, inputs: LayoutInput) -> LayoutOutput {
        self.child_layout(n, inputs, None)
    }
}

impl<M> LayoutContainingBlock for View<'_, M>
where
    M: Measure,
{
    type OofItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_oof_item_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn clear_hoisted_children(&mut self, n: NodeId) {
        self.boxes.clear_hoisted(n);
    }

    fn add_hoisted_children(&mut self, n: NodeId, hoisted: &[NodeId]) {
        self.boxes.add_hoisted(n, hoisted);
    }

    fn get_detailed_layout_info(&self, n: NodeId) -> &DetailedLayoutInfo {
        self.boxes.detailed(n)
    }
}

impl<M> CacheTree for View<'_, M>
where
    M: Measure,
{
    fn cache_get(&self, n: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        self.boxes.cached(index(n), input)
    }

    fn cache_store(&mut self, n: NodeId, input: &LayoutInput, output: LayoutOutput) {
        self.boxes.store_cache(index(n), input, output);
    }

    fn cache_clear(&mut self, n: NodeId) {
        self.boxes.clear_cache(index(n));
        self.boxes.unstretch(index(n));
        self.boxes.nodes[index(n)].widths = Widths::None;
    }
}

impl<M> LayoutBlockContainer for View<'_, M>
where
    M: Measure,
{
    type BlockContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type BlockItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_block_container_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn get_block_child_style(&self, n: NodeId) -> &Style {
        match self.boxes.nodes[index(n)].kind {
            Kind::Text(_) => &BLOCK_TEXT,
            _ => self.boxes.style_at(n),
        }
    }

    fn same_block_child_style(&self, a: NodeId, b: NodeId) -> bool {
        let text = |n: NodeId| matches!(self.boxes.nodes[index(n)].kind, Kind::Text(_));
        self.boxes.style_of[index(a)] == self.boxes.style_of[index(b)] && text(a) == text(b)
    }

    fn compute_block_child_layout(
        &mut self,
        n: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        self.child_layout(n, inputs, block_ctx)
    }

    fn may_have_floats(&self) -> bool {
        self.boxes.floaters > 0
    }
}

impl<M> LayoutFlexboxContainer for View<'_, M>
where
    M: Measure,
{
    type FlexboxContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_flexbox_container_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn get_flexbox_child_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }
}

impl<M> LayoutGridContainer for View<'_, M>
where
    M: Measure,
{
    type GridContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_grid_container_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn get_grid_child_style(&self, n: NodeId) -> &Style {
        self.boxes.style_at(n)
    }

    fn set_detailed_grid_info(&mut self, n: NodeId, info: DetailedGridInfo) {
        self.boxes.nodes[index(n)].uniform = Uniform::No;
        // Into the box it had, when it had one.
        match &mut self.boxes.nodes[index(n)].detailed {
            DetailedLayoutInfo::Grid(b) => **b = info,
            d => *d = DetailedLayoutInfo::Grid(Box::new(info)),
        }
    }
}
