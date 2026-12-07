//! How far a scroll container's content reaches, kept between layouts that change in place, so that a few boxes
//! laid out again in a long list don't mean reading every box in it again.

use sprig_dom::NodeId;
use sprig_layout::{BoxLayout, Item, LayoutResult, TextLayout};
use sprig_style::computed::Overflow;
use sprig_style::{ComputedStyle, Styles};

/// Past this many boxes and texts laid out again, a container's content is read afresh.
const MOST_CHANGED: usize = 64;

/// What a scroll container's scrollable overflow reaches in a layout: the boxes and text it holds, but not what
/// a box inside clips. Kept with which items reach furthest and which items it counts, a layout changed in place
/// is taken in from what changed alone.
#[derive(Debug)]
pub(crate) struct Extent {
    pub node: NodeId,
    right: f32,
    bottom: f32,
    /// The item that reaches furthest on each axis, or `None` when none reaches past the padding box's start.
    right_by: Option<Item>,
    bottom_by: Option<Item>,
    /// The boxes and texts it counts, by index, as bits.
    boxes: Vec<u64>,
    texts: Vec<u64>,
    /// Whether it was measured, as a scroll container, in the layout it's kept for.
    valid: bool,
    /// How many changes in place it took in.
    #[cfg(test)]
    pub updates: usize,
}

impl Extent {
    pub fn new(node: NodeId) -> Extent {
        Extent {
            node,
            right: 0.0,
            bottom: 0.0,
            right_by: None,
            bottom_by: None,
            boxes: Vec::new(),
            texts: Vec::new(),
            valid: false,
            #[cfg(test)]
            updates: 0,
        }
    }

    /// How far it scrolls on each axis in `layout`, reading everything it holds; `None` when it isn't a scroll
    /// container. With `keep`, it keeps what it needs to take in a change in place (see [`Extent::update`]).
    pub fn measure(&mut self, styles: &Styles, layout: &LayoutResult, keep: bool) -> Option<(f32, f32)> {
        self.valid = false;
        let style = styles.get(self.node)?;
        if !sprig_paint::scrolls(style) {
            return None;
        }
        let b = layout.box_of(self.node)?;
        let pad = b.padding_box();
        (self.right, self.bottom, self.right_by, self.bottom_by) = (pad.x, pad.y, None, None);
        if keep {
            for (bits, len) in [
                (&mut self.boxes, layout.boxes.len()),
                (&mut self.texts, layout.texts.len()),
            ] {
                bits.clear();
                bits.resize(len.div_ceil(64), 0);
            }
        }
        self.walk(styles, layout, layout.children(b), keep);
        self.valid = keep;
        Some(range(style, b, self.right, self.bottom))
    }

    /// Takes in a change to `layout` made in place, in the tree it was measured in: the boxes in `moved` and the
    /// texts in `texts` were laid out again, and nothing was restyled. Returns how far it scrolls now, or `None`
    /// when it has to be measured again: it wasn't kept, it moved itself, too much changed, or an item that
    /// reached furthest on an axis reaches less far now.
    pub fn update(
        &mut self,
        styles: &Styles,
        layout: &LayoutResult,
        moved: &[NodeId],
        texts: &[usize],
    ) -> Option<(f32, f32)> {
        if !self.valid || moved.len() + texts.len() > MOST_CHANGED || moved.contains(&self.node) {
            return None;
        }
        self.valid = false;
        // An item that reached furthest and now falls short is caught before another passes it; once one has,
        // what it reached before doesn't matter.
        for &n in moved {
            let i = layout.box_index(n)?;
            if counts(&self.boxes, i)? {
                let r = layout.boxes[i].rect;
                self.retake(Item::Box(i), r.right(), r.bottom())?;
            }
        }
        for &t in texts {
            let text = layout.texts.get(t)?;
            if counts(&self.texts, t)? {
                let (right, bottom) = text_reach(text);
                self.retake(Item::Text(t), right, bottom)?;
            }
        }
        self.valid = true;
        #[cfg(test)]
        {
            self.updates += 1;
        }
        let style = styles.get(self.node)?;
        let b = layout.box_of(self.node)?;
        Some(range(style, b, self.right, self.bottom))
    }

    /// Takes in where `item`, laid out again, reaches now; `None` when it reached furthest on an axis and no
    /// longer does, so what reaches furthest isn't known.
    fn retake(&mut self, item: Item, right: f32, bottom: f32) -> Option<()> {
        let short = |by: Option<Item>, was: f32, now: f32| by == Some(item) && (now < was || now.is_nan());
        if short(self.right_by, self.right, right) || short(self.bottom_by, self.bottom, bottom) {
            return None;
        }
        self.take(item, right, bottom);
        Some(())
    }

    fn take(&mut self, item: Item, right: f32, bottom: f32) {
        if right > self.right {
            (self.right, self.right_by) = (right, Some(item));
        }
        if bottom > self.bottom {
            (self.bottom, self.bottom_by) = (bottom, Some(item));
        }
    }

    fn walk(&mut self, styles: &Styles, layout: &LayoutResult, items: &[Item], keep: bool) {
        for &item in items {
            match item {
                Item::Box(i) => {
                    let b = &layout.boxes[i];
                    if keep {
                        self.boxes[i / 64] |= 1 << (i % 64);
                    }
                    self.take(item, b.rect.right(), b.rect.bottom());
                    if !styles.get(b.node).is_some_and(ComputedStyle::clips) {
                        self.walk(styles, layout, layout.children(b), keep);
                    }
                }
                Item::Text(t) => {
                    if keep {
                        self.texts[t / 64] |= 1 << (t % 64);
                    }
                    let (right, bottom) = text_reach(&layout.texts[t]);
                    self.take(item, right, bottom);
                }
            }
        }
    }
}

/// Whether bit `i` is set; `None` past the end.
fn counts(bits: &[u64], i: usize) -> Option<bool> {
    Some(bits.get(i / 64)? & (1 << (i % 64)) != 0)
}

/// How far a text reaches: its lines may be wider than its box.
fn text_reach(t: &TextLayout) -> (f32, f32) {
    (t.rect.x + t.rect.w.max(t.paragraph.content_width), t.rect.bottom())
}

/// How far box `b`, styled `style`, scrolls with content reaching `right` and `bottom`: to its end padding past
/// that, on each axis that scrolls.
fn range(style: &ComputedStyle, b: &BoxLayout, right: f32, bottom: f32) -> (f32, f32) {
    let pad = b.padding_box();
    let axis = |o: Overflow, end: f32, edge: f32| {
        if o == Overflow::Scroll {
            (end - edge).max(0.0)
        } else {
            0.0
        }
    };
    (
        axis(style.overflow_x, right + b.padding[1], pad.right()),
        axis(style.overflow_y, bottom + b.padding[2], pad.bottom()),
    )
}
