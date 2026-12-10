//! Leaves with inline boxes in their text (`inline-block`, `inline-flex`, `inline-grid`): the boxes are the leaf's
//! children, sized first, then laid out in its lines as glyphs are, and placed where the text puts them.

use sprig_flow::{Dimension, Line, Overflow, RequestedAxis, ResolveOrZero, SizingMode};
use sprig_text::InlineBox;

use super::view::{Measure, View};
use super::*;

/// What [`View::inline_layout`] works out of a leaf's inline boxes, kept from one leaf to the next.
#[derive(Default)]
pub(crate) struct Objects {
    /// Each box as its text takes it: its margin box's width, and how far it reaches above and below its baseline.
    boxes: Vec<InlineBox>,
    /// Each box's size and margins, to place it with.
    laid: Vec<(Size<f32>, sprig_flow::Rect<f32>)>,
    /// Where the text puts each box: its left edge and baseline.
    places: Vec<Point<f32>>,
}

impl<M: Measure> View<'_, M> {
    /// Lays out leaf `n`, which has inline boxes in its text: they're its children, in the text's order. Each is
    /// sized as CSS sizes an inline box, as wide as its content but no wider than the room the text has (shrink to
    /// fit, unless it has a width); the text is laid out with each box in its line as a glyph that wide, reaching
    /// as far above and below the baseline as its margin box does around its own baseline; and when laid out,
    /// each box goes where the text put it.
    pub(crate) fn inline_layout(&mut self, n: NodeId, inputs: LayoutInput) -> LayoutOutput {
        let kind = self.boxes.nodes[index(n)].kind;
        let style = self.boxes.style_at(n).clone();
        let width_only = inputs.run_mode == RunMode::ComputeSize && inputs.axis == RequestedAxis::Horizontal;
        // Taken while the boxes are laid out: one may hold inline boxes of its own.
        let mut objects = std::mem::take(&mut self.boxes.objects);
        let mut sized = false;
        // As a leaf is (see `sizing::measure_box`): the text measured in the content box.
        let mut output = sprig_flow::compute_leaf_layout(
            inputs,
            &style,
            |_, _| 0.0,
            |known, avail| {
                let room = known.width.map_or(avail.width, AvailableSpace::Definite);
                self.size_objects(n, room, &mut objects);
                sized = true;
                self.measure.text(kind, &objects.boxes, known, avail, width_only)
            },
        );
        if inputs.run_mode == RunMode::PerformLayout {
            let padding = style.padding.resolve_or_zero(inputs.parent_size, |_, _| 0.0);
            let border = style.border.resolve_or_zero(inputs.parent_size, |_, _| 0.0);
            let width = (output.size.width - padding.left - padding.right - border.left - border.right).max(0.0);
            if !sized {
                // Its size was known without measuring its text: the boxes are sized in its content box.
                self.size_objects(n, AvailableSpace::Definite(width), &mut objects);
            }
            let Objects { boxes, laid, places } = &mut objects;
            self.measure.places(kind, boxes, width, places);
            let (left, top) = (padding.left + border.left, padding.top + border.top);
            for (i, (b, &(size, margin))) in boxes.iter().zip(laid.iter()).enumerate() {
                let (Some(&k), Some(at)) = (self.boxes.kids_of(n).get(i), places.get(i)) else {
                    break;
                };
                let ks = self.boxes.style_at(k);
                let calc = |v, basis| self.boxes.resolve_calc(v, basis);
                let within = Size {
                    width: Some(width),
                    height: None,
                };
                let layout = Layout {
                    order: i as u32,
                    location: Point {
                        x: left + at.x + margin.left,
                        y: top + at.y - b.ascent + margin.top,
                    },
                    size,
                    scrollbar_size: Size::ZERO,
                    border: ks.border.resolve_or_zero(within, calc),
                    padding: ks.padding.resolve_or_zero(within, calc),
                    margin,
                };
                self.set_unrounded_layout(k, &layout);
            }
        }
        // Its first baseline is its text's, which a flex or grid container may line it up by.
        if output.baselines.first.is_none() && !width_only {
            let padding = style.padding.resolve_or_zero(inputs.parent_size, |_, _| 0.0);
            let border = style.border.resolve_or_zero(inputs.parent_size, |_, _| 0.0);
            let width = output.size.width - padding.left - padding.right - border.left - border.right;
            if let Some((first, last)) = self.measure.baselines(kind, width.max(0.0)) {
                let top = padding.top + border.top;
                output.baselines = Baselines {
                    first: Some(top + first),
                    last: Some(top + last),
                };
            }
        }
        self.boxes.objects = objects;
        output
    }

    /// Sizes the inline boxes of leaf `n` for text that has `room` across, into `objects`: each one's width (as
    /// wide as its content up to the room, if its own width is `auto`), its height laid out at that width, and how
    /// far it reaches above and below its baseline.
    fn size_objects(&mut self, n: NodeId, room: AvailableSpace, objects: &mut Objects) {
        objects.boxes.clear();
        objects.laid.clear();
        let basis = room.into_option();
        let parent_size = Size {
            width: basis,
            height: None,
        };
        for i in 0..self.node(n).len as usize {
            let k = self.boxes.kids_of(n)[i];
            let ks = self.boxes.style_at(k);
            let margin = ks
                .margin
                .resolve_or_zero(parent_size, |v, b| self.boxes.resolve_calc(v, b));
            let across = margin.left + margin.right;
            let auto = ks.size.width == Dimension::auto();
            // An inline-block sits on its last line's baseline, an inline-flex or inline-grid on its first; one
            // that clips or scrolls on its bottom margin edge.
            let last = ks.display == sprig_flow::Display::FlowRoot;
            let clips = ks.overflow.x != Overflow::Visible || ks.overflow.y != Overflow::Visible;
            let leaf = self.node(k).len == 0 && matches!(self.boxes.nodes[index(k)].kind, Kind::TextBox(..));
            let ask = |view: &mut Self, space: AvailableSpace| {
                let input = LayoutInput {
                    run_mode: RunMode::ComputeSize,
                    sizing_mode: SizingMode::InherentSize,
                    axis: RequestedAxis::Horizontal,
                    known_dimensions: Size::NONE,
                    known_dimensions_are_definite: Size {
                        width: false,
                        height: false,
                    },
                    parent_size,
                    available_space: Size {
                        width: space,
                        height: AvailableSpace::MaxContent,
                    },
                    vertical_margins_are_collapsible: Line::FALSE,
                };
                view.compute_child_layout(k, input).size.width
            };
            let width = auto.then(|| match room {
                // Shrink to fit: its max-content width if that fits, else the room, but no narrower than its
                // min-content width.
                AvailableSpace::Definite(r) => {
                    let max = ask(self, AvailableSpace::MaxContent);
                    if max <= r - across {
                        max
                    } else {
                        ask(self, AvailableSpace::MinContent).max(r - across)
                    }
                }
                space => ask(self, space),
            });
            let input = LayoutInput {
                run_mode: RunMode::PerformLayout,
                sizing_mode: SizingMode::InherentSize,
                axis: RequestedAxis::Both,
                known_dimensions: Size { width, height: None },
                known_dimensions_are_definite: Size {
                    width: width.is_some(),
                    height: false,
                },
                parent_size,
                available_space: Size {
                    width: room.map_definite_value(|r| r - across),
                    height: AvailableSpace::MaxContent,
                },
                vertical_margins_are_collapsible: Line::FALSE,
            };
            let out = self.compute_child_layout(k, input);
            let size = out.size;
            let baseline = if clips {
                None
            } else if leaf {
                // Text in the box: its lines' baselines, past the box's padding and border.
                let ks = self.boxes.style_at(k);
                let padding = ks
                    .padding
                    .resolve_or_zero(parent_size, |v, b| self.boxes.resolve_calc(v, b));
                let border = ks
                    .border
                    .resolve_or_zero(parent_size, |v, b| self.boxes.resolve_calc(v, b));
                let inner = size.width - padding.left - padding.right - border.left - border.right;
                let kind = self.boxes.nodes[index(k)].kind;
                self.measure
                    .baselines(kind, inner.max(0.0))
                    .map(|(first, l)| padding.top + border.top + if last { l } else { first })
            } else if last {
                self.text_baseline(k, true, false, DEPTH)
            } else {
                // A flex or grid container's first item's baseline (sprig-flow doesn't know a text item's).
                self.text_baseline(k, false, true, DEPTH)
            };
            let tall = margin.top + size.height + margin.bottom;
            let ascent = baseline.map_or(tall, |b| margin.top + b);
            // Raised for its height too (`vertical-align: middle`, `text-top`, `text-bottom`): it reaches that
            // much further above its baseline, and that much less below.
            let (up, down) = self.measure.box_align(self.boxes.nodes[index(n)].kind, i);
            let raise = up * ascent + down * (tall - ascent);
            objects.boxes.push(InlineBox {
                width: size.width + across,
                ascent: ascent + raise,
                descent: tall - ascent - raise,
            });
            objects.laid.push((size, margin));
        }
    }

    /// The baseline of the first (or `last`) line of text in box `k`, laid out, from the top of its border box:
    /// its first (or last) child in flow that has text, looked for `depth` boxes deep. With `item`, only its first
    /// child in flow is looked in, as a flex or grid container's first item is: one with no text has its bottom
    /// edge for a baseline.
    fn text_baseline(&mut self, k: NodeId, last: bool, item: bool, depth: u8) -> Option<f32> {
        let n = self.boxes.kids_of(k).len();
        for i in 0..n {
            let kid = self.boxes.kids_of(k)[if last { n - 1 - i } else { i }];
            if self.boxes.out_of_flow(kid) || self.boxes.style_at(kid).display == sprig_flow::Display::None {
                continue;
            }
            let l = *self.boxes.layout(kid);
            let kind = self.boxes.nodes[index(kid)].kind;
            let found = if matches!(kind, Kind::Text(_) | Kind::TextBox(..)) {
                let inner = l.size.width - l.padding.left - l.padding.right - l.border.left - l.border.right;
                self.measure
                    .baselines(kind, inner.max(0.0))
                    .map(|(first, end)| l.padding.top + l.border.top + if last { end } else { first })
            } else if depth > 0 {
                self.text_baseline(kid, last, false, depth - 1)
            } else {
                None
            };
            if let Some(b) = found {
                return Some(l.location.y + b);
            }
            if item {
                return Some(l.location.y + l.size.height);
            }
        }
        None
    }
}

/// How deep in an inline box its line of text is looked for.
const DEPTH: u8 = 8;
