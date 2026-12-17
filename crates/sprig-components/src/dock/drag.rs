//! A tab dragged over a drawn dock: which stack and where it would go (or that it would float), the hint that
//! shows it, the ghost that follows the pointer, and the layout changed when it's let go. Every front end draws
//! its dock its own way and shares these.

use sprig_document::{Document, NodeId, Translate};

use super::{DockLayout, DropZone};

/// A stack as drawn: its [`crate::DOCK_STACK`] element, its tab strip and its [`crate::DOCK_HINT`], and which
/// panels are in it: `len` of them from number `first` ([`DockLayout::panel`]'s count). The tab strip's
/// children are the panels' tabs, in order.
#[derive(Clone, Copy, Debug)]
pub struct StackAt {
    pub node: NodeId,
    pub tabs: NodeId,
    pub hint: NodeId,
    pub first: usize,
    pub len: usize,
}

/// Where a dragged tab would go if let go now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockDrop {
    /// By stack `k` (its index in the stacks given), as the zone says.
    Zone(usize, DropZone),
    /// Among stack `k`'s tabs, at `index` (counted without the dragged tab); the bar that shows where is `x`
    /// pixels across the stack.
    Tab(usize, usize, f32),
    /// In a floating window of its own: its top left `x`, `y` from the dock's, and its size `w` by `h`.
    Float { x: f32, y: f32, w: f32, h: f32 },
}

impl DockDrop {
    /// The stack it goes by, unless it floats.
    pub fn stack(self) -> Option<usize> {
        match self {
            DockDrop::Zone(k, _) | DockDrop::Tab(k, ..) => Some(k),
            DockDrop::Float { .. } => None,
        }
    }
}

/// How far from the pointer the ghost of a dragged tab is drawn, right and down.
pub const GHOST_OFFSET: (f32, f32) = (12.0, 10.0);

/// The least a floating window is sized: wide and high.
pub const FLOAT_MIN: (f32, f32) = (120.0, 80.0);

/// The most a panel floated from a bigger stack is sized: wide and high.
const FLOAT_MAX: (f32, f32) = (480.0, 360.0);

/// How much of a floating window stays in a dock `dock_w` by `dock_h` however it's moved, across and down, so its
/// bar can be grabbed.
const FLOAT_KEEP: (f32, f32) = (48.0, 24.0);

/// Where a floating window `w` wide goes when its top left is asked to be at `x`, `y` in a dock `dock_w` by
/// `dock_h`: enough of it, and all of its bar, kept in the dock.
pub fn float_at(dock_w: f32, dock_h: f32, x: f32, y: f32, w: f32) -> (f32, f32) {
    let x = x.min(dock_w - FLOAT_KEEP.0).max(FLOAT_KEEP.0 - w);
    let y = y.min(dock_h - FLOAT_KEEP.1).max(0.0);
    (x.round(), y.round())
}

/// Where panel number `panel`, dragged to page point `at` in dock element `dock`, would go among `stacks` (drawn
/// bottom to top), if anywhere: a stack's middle or edge, or a place among a stack's tabs (not where it is
/// already); an empty dock's middle; or, let go over its own stack's body when that wouldn't move it among the
/// stacks, or over none, a floating window of its own by the pointer (all in the dock, where it fits), sized as its
/// stack is. Nowhere that `layout`'s options or lock refuse: [`DockLayout::drop_at`] would change nothing there.
pub fn drop_target(
    doc: &Document,
    dock: NodeId,
    layout: &DockLayout,
    stacks: &[StackAt],
    panel: usize,
    at: (f32, f32),
) -> Option<DockDrop> {
    let drop = drop_place(doc, dock, stacks, panel, at)?;
    layout.clone().drop_at(stacks, panel, drop).then_some(drop)
}

/// Where a floating window holding a panel of the stack drawn as element `stack` starts, in dock element `dock`:
/// a little down and right of the stack, sized as it is (within limits), all in the dock where it fits.
pub fn float_rect(doc: &Document, dock: NodeId, stack: NodeId) -> Option<(f32, f32, f32, f32)> {
    let area = doc.element_rect(dock)?;
    let r = doc.element_rect(stack)?;
    let (w, h) = (r.w.clamp(FLOAT_MIN.0, FLOAT_MAX.0), r.h.clamp(FLOAT_MIN.1, FLOAT_MAX.1));
    let x = (r.x - area.x + 24.0).min(area.w - w).max(0.0).round();
    let y = (r.y - area.y + 24.0).min(area.h - h).max(0.0).round();
    Some((x, y, w, h))
}

/// Where a drop at `at` would go, before the layout's options have a say.
fn drop_place(doc: &Document, dock: NodeId, stacks: &[StackAt], panel: usize, at: (f32, f32)) -> Option<DockDrop> {
    let (x, y) = at;
    let float = || {
        let area = doc.element_rect(dock)?;
        let from = stacks
            .iter()
            .find(|s| (s.first..s.first + s.len).contains(&panel))
            .and_then(|s| doc.element_rect(s.node));
        let (w, h) = from.map_or(FLOAT_MIN, |r| (r.w, r.h));
        let (w, h) = (w.clamp(FLOAT_MIN.0, FLOAT_MAX.0), h.clamp(FLOAT_MIN.1, FLOAT_MAX.1));
        // The tab's place in the window's strip under the pointer, and all of the window in the dock if it fits.
        let fx = (x - area.x - 24.0).min(area.w - w).max(0.0).round();
        let fy = (y - area.y - 16.0).min(area.h - h).max(0.0).round();
        Some(DockDrop::Float { x: fx, y: fy, w, h })
    };
    let Some(k) = stacks
        .iter()
        .rposition(|s| doc.element_rect(s.node).is_some_and(|r| r.contains(x, y)))
    else {
        return float();
    };
    let s = stacks[k];
    let own = (s.first..s.first + s.len).contains(&panel);
    if s.len == 0 {
        return Some(DockDrop::Zone(k, DropZone::Center));
    }
    if doc.element_rect(s.tabs).is_some_and(|r| r.contains(x, y)) {
        if own && s.len == 1 {
            return None;
        }
        // Among the tabs: before the first whose middle is right of the pointer, the dragged one not counted.
        let (mut index, mut left_of, mut right_of) = (0, None, None);
        for (i, tab) in doc.tree().children(s.tabs).enumerate() {
            let Some(r) = doc.element_rect(tab).filter(|_| s.first + i != panel) else {
                continue;
            };
            if x > r.x + r.w / 2.0 {
                index += 1;
                right_of = Some(r.x + r.w);
            } else if left_of.is_none() {
                left_of = Some(r.x);
            }
        }
        if own && index == panel - s.first {
            return None;
        }
        let stack = doc.element_rect(s.node)?;
        let bar = right_of
            .map(|r| r + 1.0)
            .or(left_of.map(|l| l - 1.0))
            .unwrap_or(stack.x);
        return Some(DockDrop::Tab(k, index, bar - stack.x));
    }
    let (across, down) = doc.fraction_in(s.node, x, y)?;
    let zone = DropZone::at(across, down);
    if own && (zone == DropZone::Center || s.len == 1) {
        return float();
    }
    Some(DockDrop::Zone(k, zone))
}

/// Shows `drop` on its stack's hint (the zone's half, or a bar between tabs) and hides every other stack's.
pub fn show_drop(doc: &mut Document, stacks: &[StackAt], drop: Option<DockDrop>) {
    for (k, s) in stacks.iter().enumerate() {
        let (zone, bar) = match drop {
            Some(DockDrop::Zone(j, z)) if j == k => (Some(z), None),
            Some(DockDrop::Tab(j, _, x)) if j == k => (None, Some(x)),
            _ => (None, None),
        };
        doc.set_class(s.hint, "on", zone.is_some() || bar.is_some());
        for z in DropZone::ALL {
            doc.set_class(s.hint, z.class(), zone == Some(z));
        }
        doc.set_class(s.hint, "tab", bar.is_some());
        doc.set_offset(s.hint, bar.map(|x| Translate::px(x, 0.0)));
    }
}

/// Shows `ghost` (a [`crate::DOCK_GHOST`] in dock element `dock`) by the pointer at page point `at` while there's
/// a tab dragged, as a window when it would float, and hides it when `at` is `None`.
pub fn show_ghost(doc: &mut Document, dock: NodeId, ghost: NodeId, at: Option<(f32, f32)>, floats: bool) {
    doc.set_class(ghost, "on", at.is_some());
    doc.set_class(ghost, "float", at.is_some() && floats);
    if let Some((x, y)) = at
        && let Some(r) = doc.element_rect(dock)
    {
        doc.set_offset(
            ghost,
            Some(Translate::px(x - r.x + GHOST_OFFSET.0, y - r.y + GHOST_OFFSET.1)),
        );
    }
}

impl DockLayout {
    /// Docks panel number `panel` where `drop` says, among `stacks` as they were drawn from this layout: true
    /// when the layout changed, false when nothing moved or the options or lock refused it.
    pub fn drop_at(&mut self, stacks: &[StackAt], panel: usize, drop: DockDrop) -> bool {
        let Some(name) = self.panel(panel).map(str::to_owned) else {
            return false;
        };
        let Some(at) = drop.stack().and_then(|k| stacks.get(k)) else {
            if let DockDrop::Float { x, y, w, h } = drop {
                return self.float(&name, x, y, w, h);
            }
            return false;
        };
        if at.len == 0 {
            return self.dock_alone(&name);
        }
        let beside = if at.first == panel { at.first + 1 } else { at.first };
        let Some(beside) = self.panel(beside).map(str::to_owned) else {
            return false;
        };
        match drop {
            DockDrop::Zone(_, zone) => self.dock(&name, &beside, zone),
            DockDrop::Tab(_, index, _) => self.dock_at(&name, &beside, index),
            DockDrop::Float { .. } => false,
        }
    }
}
