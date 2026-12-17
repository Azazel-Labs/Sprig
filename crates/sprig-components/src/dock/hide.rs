//! Auto-hide: a docked stack unpinned to tabs along one of the dock's sides, sliding out over the dock while it's
//! looked at, and pinned back where it was.

use sprig_document::Rect;

use super::{Dock, DockLayout, DropZone};

/// How thick the strip of a side's hidden tabs is, in pixels: the room a dock keeps along a side that has any.
pub const SIDE_TAB_SIZE: f32 = 24.0;

/// One of a dock's sides, where hidden stacks' tabs run: along the left and right, turned to read up and down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    /// Every side, in the order a dock draws their strips.
    pub const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

    /// The class the theme draws the side's strip and flyout with.
    pub fn class(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
            Side::Top => "top",
            Side::Bottom => "bottom",
        }
    }

    /// Whether its tabs run up and down (the left and right sides).
    pub fn upright(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }

    /// The dock side nearest to a stack drawn at `stack` in a dock drawn at `dock`: the one it touches, the
    /// nearer of left and right before top and bottom.
    pub fn nearest(stack: Rect, dock: Rect) -> Side {
        let gaps = [
            (stack.x - dock.x, Side::Left),
            (dock.x + dock.w - (stack.x + stack.w), Side::Right),
            (stack.y - dock.y, Side::Top),
            (dock.y + dock.h - (stack.y + stack.h), Side::Bottom),
        ];
        gaps.into_iter()
            .fold(
                (f32::INFINITY, Side::Left),
                |best, g| if g.0 < best.0 { g } else { best },
            )
            .1
    }

    /// The zone a stack on this side of the dock is docked back in.
    fn zone(self) -> DropZone {
        match self {
            Side::Left => DropZone::Left,
            Side::Right => DropZone::Right,
            Side::Top => DropZone::Top,
            Side::Bottom => DropZone::Bottom,
        }
    }
}

/// Where a hidden stack is pinned back: on the `zone` side of the part of the dock that holds the panels it was
/// docked `beside`, taking `share` (0 to 1) of the split. With none of them docked any more, it goes on its side
/// of the whole dock.
#[derive(Clone, Debug, PartialEq)]
pub struct Back {
    pub zone: DropZone,
    pub share: f32,
    pub beside: Vec<String>,
}

/// A stack hidden to tabs along a `side` of the dock: its flyout is `size` pixels across (wide on the left and
/// right, high on the top and bottom), and it's pinned back where `back` says.
#[derive(Clone, Debug, PartialEq)]
pub struct Collapsed {
    pub side: Side,
    pub size: f32,
    pub dock: Dock,
    pub back: Back,
}

impl DockLayout {
    /// The hidden stacks, in the order their tabs are counted.
    pub fn collapsed(&self) -> &[Collapsed] {
        &self.collapsed
    }

    /// The hidden stacks, for a front end to store a flyout's new size or a stack's shown tab.
    pub fn collapsed_mut(&mut self) -> &mut [Collapsed] {
        &mut self.collapsed
    }

    /// Which hidden stack holds `panel`, if one does.
    pub fn collapsed_holding(&self, panel: &str) -> Option<usize> {
        self.collapsed.iter().position(|c| c.dock.panels_has(panel))
    }

    /// Whether `panel`'s stack may be hidden to the side: it's docked (not floating or hidden), every panel in it
    /// allows [auto-hide](super::PanelOptions::auto_hide), and the layout isn't locked.
    pub fn may_hide(&self, panel: &str) -> bool {
        !self.locked
            && self.root.panels_has(panel)
            && matches!(self.root.stack_ref(panel), Some(Dock::Stack { panels, .. })
                if panels.iter().all(|p| self.options(p).auto_hide))
    }

    /// Hides the stack `panel` is in to tabs along the dock's `side`, its flyout `size` pixels across; its split
    /// gives its room to the other side, and [`DockLayout::pin`] puts it back there. False, changing nothing,
    /// when it [may not hide](DockLayout::may_hide).
    pub fn unpin(&mut self, panel: &str, side: Side, size: f32) -> bool {
        if !self.may_hide(panel) {
            return false;
        }
        let back = take_stack(&mut self.root, panel).expect("the dock holds it");
        let (dock, back) = back;
        self.collapsed.push(Collapsed {
            side,
            size: size.max(super::FLOAT_MIN.0.min(super::FLOAT_MIN.1)).round(),
            dock,
            back,
        });
        true
    }

    /// Docks hidden `panel`'s stack back where it was hidden from, at the share it had. False, changing nothing,
    /// when it isn't hidden or the layout is locked.
    pub fn pin(&mut self, panel: &str) -> bool {
        let Some(i) = self.collapsed_holding(panel).filter(|_| !self.locked) else {
            return false;
        };
        let Collapsed { side, dock, back, .. } = self.collapsed.remove(i);
        if self.root.is_empty() {
            self.root = dock;
            return true;
        }
        let present: Vec<&String> = back.beside.iter().filter(|p| self.root.panels_has(p)).collect();
        let (zone, share) = if present.is_empty() || back.zone == DropZone::Center {
            (side.zone(), 0.25)
        } else {
            (back.zone, back.share)
        };
        // The smallest part of the dock that holds every panel it was beside.
        let mut path = Vec::new();
        let mut look = &self.root;
        while let Dock::Split { first, second, .. } = look
            && !present.is_empty()
        {
            if present.iter().all(|p| first.panels_has(p)) {
                (look, _) = (first, path.push(false));
            } else if present.iter().all(|p| second.panels_has(p)) {
                (look, _) = (second, path.push(true));
            } else {
                break;
            }
        }
        let mut at = &mut self.root;
        for second in path {
            let Dock::Split { first, second: s, .. } = at else {
                unreachable!()
            };
            at = if second { s } else { first };
        }
        let other = std::mem::take(at);
        let vertical = matches!(zone, DropZone::Top | DropZone::Bottom);
        *at = if matches!(zone, DropZone::Left | DropZone::Top) {
            Dock::split(vertical, share, dock, other)
        } else {
            Dock::split(vertical, 1.0 - share, other, dock)
        };
        true
    }
}

/// Takes the stack holding `panel` out of `d`, with where it was: its split becomes its other side.
fn take_stack(d: &mut Dock, panel: &str) -> Option<(Dock, Back)> {
    if matches!(d, Dock::Stack { .. }) {
        if !d.panels_has(panel) {
            return None;
        }
        let empty = Dock::Stack {
            panels: Vec::new(),
            current: 0,
            group: d.group().map(str::to_owned),
        };
        let back = Back {
            zone: DropZone::Center,
            share: 1.0,
            beside: Vec::new(),
        };
        return Some((std::mem::replace(d, empty), back));
    }
    let Dock::Split {
        vertical,
        fraction,
        first,
        second,
    } = d
    else {
        unreachable!()
    };
    let (vertical, fraction) = (*vertical, *fraction);
    let is_first = first.panels_has(panel);
    if !is_first && !second.panels_has(panel) {
        return None;
    }
    let part = if is_first { &mut **first } else { &mut **second };
    if !matches!(part, Dock::Stack { .. }) {
        return take_stack(part, panel);
    }
    let stack = std::mem::take(part);
    let zone = match (is_first, vertical) {
        (true, false) => DropZone::Left,
        (true, true) => DropZone::Top,
        (false, false) => DropZone::Right,
        (false, true) => DropZone::Bottom,
    };
    let share = if is_first { fraction } else { 1.0 - fraction };
    let Dock::Split { first, second, .. } = std::mem::take(d) else {
        unreachable!()
    };
    let other = if is_first { *second } else { *first };
    let mut beside = Vec::new();
    other.panels(&mut beside);
    let beside = beside.into_iter().map(str::to_owned).collect();
    *d = other;
    Some((stack, Back { zone, share, beside }))
}
