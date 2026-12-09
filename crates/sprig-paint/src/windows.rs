//! Scroll containers: which of their children are drawn, and their scrollbars.

use super::*;

/// Whether a box is a scroll container: its content moves inside its padding box, through a transform of its
/// own (see [`scroll`]).
pub fn scrolls(style: &ComputedStyle) -> bool {
    style.overflow_x == Overflow::Scroll || style.overflow_y == Overflow::Scroll
}

/// Whether what draws in `reach` draws into `window`, both from the same point.
#[inline]
pub(crate) fn into_window(r: [f32; 4], window: [f32; 4]) -> bool {
    r[2] > window[0] && r[0] < window[2] && r[3] > window[1] && r[1] < window[3]
}

/// A reach for what may draw anywhere.
pub(crate) const ANYWHERE: [f32; 4] = [f32::NEG_INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::INFINITY];

/// Puts `item` and all it holds in unit `u`, a scroll container's child that isn't drawn.
pub(crate) fn mark_culled(layout: &LayoutResult, index: &mut PaintIndex, item: Item, u: u32) {
    match item {
        Item::Text(t) => index.text_units[t] = u,
        Item::Box(i) => {
            index.box_units[i] = u;
            for &child in layout.children(&layout.boxes[i]) {
                mark_culled(layout, index, child, u);
            }
        }
    }
}

/// The unit `item` was put in, when it's a scroll container's child.
pub(crate) fn box_unit(index: &PaintIndex, item: Item) -> Option<u32> {
    match item {
        Item::Box(i) => index.box_units.get(i).copied(),
        Item::Text(t) => index.text_units.get(t).copied(),
    }
}

/// What of the content of the scroll container at box `i` is drawn: see [`Window`].
pub(crate) fn window_rect(layout: &LayoutResult, media: &Media, i: usize) -> [f32; 4] {
    let b = &layout.boxes[i];
    let p = b.padding_box();
    let (x, y) = media.scroll_offset(b.node);
    let (cx, cy) = (CHUNK, CHUNK);
    let (x0, y0) = ((x / cx).floor() * cx, (y / cy).floor() * cy);
    [x0, y0, x0 + cx + p.w, y0 + cy + p.h]
}

/// A scroll container's scrollbar along one axis, in the coordinates its box is drawn in: the lane along its
/// padding box's edge the thumb moves in, and the thumb, as long as the view is of all there is to see. Scrollbars
/// overlay the content, as on phones, so they take no room from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrollbar {
    pub vertical: bool,
    pub lane: Rect,
    pub thumb: Rect,
}

/// How far a thumb is from the edges of its lane.
pub const SCROLLBAR_INSET: f32 = 2.0;

/// The shortest a thumb gets, so it can still be grabbed.
pub(crate) const MIN_THUMB: f32 = 24.0;

/// The thumb's color when `scrollbar-color` is `auto`: a grey that shows on light and dark pages.
pub(crate) const THUMB: Color = Color::rgba(0.47, 0.47, 0.47, 0.6);

/// How thick a scroll container's scrollbars are, lane and all: none at `scrollbar-width: none`.
pub fn scrollbar_thickness(style: &ComputedStyle) -> Option<f32> {
    match style.scrollbar_width {
        ScrollbarWidth::Auto => Some(12.0),
        ScrollbarWidth::Thin => Some(8.0),
        ScrollbarWidth::None => None,
    }
}

/// The scrollbars of a scroll container with padding box `padding`, scrolled by `offset` of `range`: the
/// vertical one first, then the horizontal one, each where its axis scrolls and there's somewhere to scroll to.
pub fn scrollbars(
    padding: Rect,
    offset: (f32, f32),
    range: (f32, f32),
    style: &ComputedStyle,
) -> [Option<Scrollbar>; 2] {
    let Some(t) = scrollbar_thickness(style) else {
        return [None, None];
    };
    let y = style.overflow_y == Overflow::Scroll && range.1 > 0.0;
    let x = style.overflow_x == Overflow::Scroll && range.0 > 0.0;
    let bar = |vertical: bool| {
        let (lane, view, range, offset) = if vertical {
            let h = padding.h - if x { t } else { 0.0 };
            (
                Rect::new(padding.x + padding.w - t, padding.y, t, h),
                padding.h,
                range.1,
                offset.1,
            )
        } else {
            let w = padding.w - if y { t } else { 0.0 };
            (
                Rect::new(padding.x, padding.y + padding.h - t, w, t),
                padding.w,
                range.0,
                offset.0,
            )
        };
        let i = SCROLLBAR_INSET;
        let along = if vertical { lane.h } else { lane.w } - 2.0 * i;
        if along <= 0.0 || t <= 2.0 * i {
            return None;
        }
        let len = (along * view / (view + range)).max(MIN_THUMB).min(along);
        let at = (along - len) * (offset / range).clamp(0.0, 1.0);
        let thumb = if vertical {
            Rect::new(lane.x + i, lane.y + i + at, t - 2.0 * i, len)
        } else {
            Rect::new(lane.x + i + at, lane.y + i, len, t - 2.0 * i)
        };
        Some(Scrollbar { vertical, lane, thumb })
    };
    [y.then(|| bar(true)).flatten(), x.then(|| bar(false)).flatten()]
}

/// The commands that draw a scroll container's scrollbars (see [`scrollbars`]), over its content and inside its
/// clip: each one's track, when `scrollbar-color` gives it one that shows, then its thumb.
pub(crate) fn scrollbar_cmds(
    cmds: &mut Vec<Cmd>,
    padding: Rect,
    offset: (f32, f32),
    range: (f32, f32),
    style: &ComputedStyle,
) {
    if style.visibility != Visibility::Visible {
        return;
    }
    let (thumb, track) = match style.scrollbar_color {
        Some((thumb, track)) => (thumb.resolve(style.color), track.resolve(style.color)),
        None => (THUMB, Color::TRANSPARENT),
    };
    for bar in scrollbars(padding, offset, range, style).into_iter().flatten() {
        if !track.is_transparent() {
            cmds.push(Cmd::Fill {
                shape: RRect::new(bar.lane, [0.0; 4]),
                paint: Paint::Solid(track),
            });
        }
        if !thumb.is_transparent() {
            let r = bar.thumb.w.min(bar.thumb.h) / 2.0;
            cmds.push(Cmd::Fill {
                shape: RRect::new(bar.thumb, [r; 4]),
                paint: Paint::Solid(thumb),
            });
        }
    }
}

/// The transform a scroll container draws its content through, scrolled by `offset`.
pub(crate) fn scroll_transform((x, y): (f32, f32)) -> Cmd {
    Cmd::PushTransform([1.0, 0.0, 0.0, 1.0, -x, -y])
}

/// A scroll container's culling chunk, in CSS pixels: see [`Window`]. Crossing into a chunk draws about a chunk's
/// worth of children, so a small one keeps those frames short.
pub(crate) const CHUNK: f32 = 32.0;

/// What of a scroll container's content is drawn: from the start of the chunk its scroll offset is in, as far
/// as the scrollport reaches from the end of that chunk, a chunk being [`CHUNK`] pixels. The scrollport is always
/// inside, with at most a chunk more. A child whose drawing is all outside isn't drawn; scrolling only moves the content, unless it's into a chunk where other children are
/// drawn: then the window slides along ([`slide`]), the children that left cut from the list and those that came
/// drawn into it, or the list is drawn again, from the children's reaches. Being a function of the scroll offset
/// alone, a list patched and one built afresh at the same offset draw the same children.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    /// The scroll container's box.
    pub(crate) scroller: u32,
    /// What's drawn, `[x0, y0, x1, y1]` from the top left of its padding box, unscrolled.
    pub(crate) rect: [f32; 4],
    /// Its children's units, one after another in [`PaintIndex::units`].
    pub(crate) first: u32,
    pub(crate) count: u32,
    /// Whether its children's reaches are in order down the page, the tops and the bottoms each never higher
    /// than the one before, as a list's rows are: then those that reach into any band across it are a run of
    /// them, found by binary search, and moving the window looks at no others ([`span_of`]).
    pub(crate) sorted: bool,
    /// When sorted, the children from `first` that may be drawn: none outside it is.
    pub(crate) span: (u32, u32),
}

/// The units of a sorted window's children that reach into `rect` from top to bottom: the only ones that may be
/// drawn in it (see [`Window::sorted`]).
pub(crate) fn span_of(units: &[Unit], rect: [f32; 4]) -> (u32, u32) {
    let a = units.partition_point(|u| u.reach[3] <= rect[1]);
    let b = units.partition_point(|u| u.reach[1] < rect[3]).max(a);
    (a as u32, b as u32)
}

/// Whether reaches are in order down the page (see [`Window::sorted`]).
#[inline]
pub(crate) fn in_order(above: [f32; 4], below: [f32; 4]) -> bool {
    above[1] <= below[1] && above[3] <= below[3]
}

/// A child of a scroll container, drawn when its drawing reaches into the container's [`Window`]: a patch that
/// changes what's in it checks it still does, or still doesn't.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Unit {
    pub(crate) item: Item,
    /// Its container's window, in [`PaintIndex::windows`].
    pub(crate) window: u32,
    pub(crate) drawn: bool,
    /// Where it and what it holds may draw, `[x0, y0, x1, y1]` from the top left of the container's padding box
    /// ([`ANYWHERE`] when that can't be told): worked out when it's built, and again when a patch changes it.
    pub(crate) reach: [f32; 4],
    /// When drawn, its commands: all it draws, one run of the list, which [`splice`] takes out when it's
    /// removed or scrolled out of the window.
    pub(crate) cmds: Span,
}
