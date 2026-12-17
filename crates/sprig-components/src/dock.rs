//! Docking: panels in stacks of tabs, stacks in splits, a tab dropped on another stack's middle (to join it) or
//! edge (to split it), panels floated in windows of their own, stacks hidden to tabs along the dock's sides, and
//! the layout saved as a line of text.
//!
//! A [`DockLayout`] is data the app owns, as it owns a split's fraction: `sprig-im`'s `Ui::dock` and the widget
//! toolkit's `dock` draw it and change it as the user drags tabs and splitters, and the app saves
//! its text (`layout.to_string()`) to open the same layout next time ([`str::parse`] reads it back).
//!
//! What the user may do to each panel is the app's to say, with [`PanelOptions`]: whether it closes, floats,
//! hides to the side, moves to another stack or along its own, and which [groups](Dock::stack_in) of stacks it
//! may go in. [`DockLayout::set_locked`] freezes the whole arrangement. The options aren't in the text: the app
//! sets them on a layout it reads back.
//!
//! ```
//! use sprig_components::dock::{Dock, DockLayout, DropZone};
//!
//! let mut layout = DockLayout::new(Dock::h(0.25, Dock::stack(["Hierarchy"]), Dock::stack(["Scene", "Log"])));
//! // The log, dragged to the bottom edge of the scene, goes under it.
//! assert!(layout.dock("Log", "Scene", DropZone::Bottom));
//! assert_eq!(layout.to_string(), "h0.25([Hierarchy],v0.5([Scene],[Log]))");
//! assert_eq!(layout.to_string().parse::<DockLayout>(), Ok(layout));
//! ```

use std::collections::BTreeMap;

mod drag;
mod hide;
mod policy;
mod text;
pub use drag::{DockDrop, FLOAT_MIN, GHOST_OFFSET, StackAt, drop_target, float_at, float_rect, show_drop, show_ghost};
pub use hide::{Back, Collapsed, SIDE_TAB_SIZE, Side};
pub use policy::{CloseScope, PanelOptions, TabAction};
pub use text::DockParseError;

/// One part of a [`DockLayout`]: a stack of panels behind tabs, or two parts split.
#[derive(Clone, Debug, PartialEq)]
pub enum Dock {
    /// Panels shown one at a time, chosen by a strip of tabs: `current` is the index of the one shown. A stack
    /// in a `group` takes only panels whose [`PanelOptions::groups`] name it (or name none); one in no group
    /// takes only those that name none.
    Stack {
        panels: Vec<String>,
        current: usize,
        group: Option<String>,
    },
    /// Two parts side by side, or one over the other when `vertical`: the first takes `fraction` (0 to 1) of the
    /// room, and the bar between them is dragged to change it.
    Split {
        vertical: bool,
        fraction: f32,
        first: Box<Dock>,
        second: Box<Dock>,
    },
}

impl Default for Dock {
    /// A stack with no panels.
    fn default() -> Self {
        Dock::Stack {
            panels: Vec::new(),
            current: 0,
            group: None,
        }
    }
}

impl Dock {
    /// A stack of `panels`, the first shown.
    pub fn stack<S: Into<String>>(panels: impl IntoIterator<Item = S>) -> Dock {
        Dock::Stack {
            panels: panels.into_iter().map(Into::into).collect(),
            current: 0,
            group: None,
        }
    }

    /// A stack of `panels` in `group`, the first shown: only panels allowed in the group go in it, and a stack
    /// split off it is in it too.
    pub fn stack_in<S: Into<String>>(group: &str, panels: impl IntoIterator<Item = S>) -> Dock {
        Dock::Stack {
            panels: panels.into_iter().map(Into::into).collect(),
            current: 0,
            group: Some(group.to_owned()),
        }
    }

    /// `first` on the left taking `fraction` of the width, `second` on the right.
    pub fn h(fraction: f32, first: Dock, second: Dock) -> Dock {
        Dock::split(false, fraction, first, second)
    }

    /// `first` on top taking `fraction` of the height, `second` under it.
    pub fn v(fraction: f32, first: Dock, second: Dock) -> Dock {
        Dock::split(true, fraction, first, second)
    }

    fn split(vertical: bool, fraction: f32, first: Dock, second: Dock) -> Dock {
        Dock::Split {
            vertical,
            fraction: fraction.clamp(0.0, 1.0),
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    /// A stack with no panels in it.
    pub fn is_empty(&self) -> bool {
        matches!(self, Dock::Stack { panels, .. } if panels.is_empty())
    }

    /// A stack's group, `None` for a split or a stack in none.
    pub fn group(&self) -> Option<&str> {
        match self {
            Dock::Stack { group, .. } => group.as_deref(),
            Dock::Split { .. } => None,
        }
    }

    /// The stack `panel` is in.
    fn stack_of(&mut self, panel: &str) -> Option<&mut Dock> {
        match self {
            Dock::Stack { panels, .. } => panels.iter().any(|p| p == panel).then_some(self),
            Dock::Split { first, second, .. } => first.stack_of(panel).or_else(|| second.stack_of(panel)),
        }
    }

    /// The stack `panel` is in, to look at.
    fn stack_ref(&self, panel: &str) -> Option<&Dock> {
        match self {
            Dock::Stack { panels, .. } => panels.iter().any(|p| p == panel).then_some(self),
            Dock::Split { first, second, .. } => first.stack_ref(panel).or_else(|| second.stack_ref(panel)),
        }
    }

    /// Takes `panel` out, and a split left with an empty side gives its place to the other side.
    fn remove(&mut self, panel: &str) -> bool {
        match self {
            Dock::Stack { panels, current, .. } => {
                let Some(i) = panels.iter().position(|p| p == panel) else {
                    return false;
                };
                panels.remove(i);
                if i < *current || *current >= panels.len() {
                    *current = current.saturating_sub(1);
                }
                true
            }
            Dock::Split { first, second, .. } => {
                let found = first.remove(panel) || second.remove(panel);
                self.drop_empty_side();
                found
            }
        }
    }

    /// A split with an empty stack on one side becomes its other side.
    fn drop_empty_side(&mut self) {
        let Dock::Split { first, second, .. } = self else {
            return;
        };
        let kept = if first.is_empty() {
            Some(std::mem::take(&mut **second))
        } else if second.is_empty() {
            Some(std::mem::take(&mut **first))
        } else {
            None
        };
        if let Some(kept) = kept {
            *self = kept;
        }
    }

    fn panels_has(&self, panel: &str) -> bool {
        match self {
            Dock::Stack { panels, .. } => panels.iter().any(|p| p == panel),
            Dock::Split { first, second, .. } => first.panels_has(panel) || second.panels_has(panel),
        }
    }

    fn panels<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Dock::Stack { panels, .. } => out.extend(panels.iter().map(String::as_str)),
            Dock::Split { first, second, .. } => {
                first.panels(out);
                second.panels(out);
            }
        }
    }

    /// The first stack, left to right and top to bottom, that `ok` takes.
    fn first_stack(&mut self, ok: &dyn Fn(&Dock) -> bool) -> Option<&mut Dock> {
        if let Dock::Split { first, second, .. } = self {
            return first.first_stack(ok).or_else(|| second.first_stack(ok));
        }
        ok(self).then_some(self)
    }
}

/// Where on a stack a dragged tab is let go: its middle, to join the stack as a tab, or an edge, to split the
/// stack and go on that side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DropZone {
    Center,
    Left,
    Right,
    Top,
    Bottom,
}

impl DropZone {
    /// The zone a drop at `(across, down)`, fractions (0 to 1) of a stack's width and height, falls in: the
    /// nearest edge within a quarter of it, else the middle.
    pub fn at(across: f32, down: f32) -> DropZone {
        let edges = [
            (across, DropZone::Left),
            (1.0 - across, DropZone::Right),
            (down, DropZone::Top),
            (1.0 - down, DropZone::Bottom),
        ];
        let (near, zone) =
            edges.into_iter().fold(
                (f32::INFINITY, DropZone::Center),
                |best, e| {
                    if e.0 < best.0 { e } else { best }
                },
            );
        if near < 0.25 { zone } else { DropZone::Center }
    }

    /// The class the theme draws the zone's hint with, on a stack's `sp-dock-hint`.
    pub fn class(self) -> &'static str {
        match self {
            DropZone::Center => "center",
            DropZone::Left => "left",
            DropZone::Right => "right",
            DropZone::Top => "top",
            DropZone::Bottom => "bottom",
        }
    }

    /// Every zone, for turning their classes off.
    pub const ALL: [DropZone; 5] = [
        DropZone::Center,
        DropZone::Left,
        DropZone::Right,
        DropZone::Top,
        DropZone::Bottom,
    ];
}

/// Panels floating in a window of their own, over the dock: its place and size, in pixels from the dock's top
/// left, and what's in it, docked as in the dock itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Floating {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub dock: Dock,
}

/// Panels docked in stacks and splits, floating in windows over them, and hidden to tabs along the dock's sides:
/// what the user arranged, for the app to keep and save, with what the app lets the user do to it.
#[derive(Clone, Debug, PartialEq)]
pub struct DockLayout {
    root: Dock,
    floating: Vec<Floating>,
    collapsed: Vec<Collapsed>,
    /// The options of panels without their own.
    defaults: PanelOptions,
    options: BTreeMap<String, PanelOptions>,
    locked: bool,
    /// Whether a tab's right click (or Context Menu, Shift+F10) opens its menu, and the built-in actions left
    /// out of it.
    tab_menu: bool,
    hidden_actions: Vec<TabAction>,
}

impl Default for DockLayout {
    /// An empty dock.
    fn default() -> Self {
        DockLayout::from_parts(Dock::default(), Vec::new(), Vec::new())
    }
}

impl DockLayout {
    /// A layout of `root`, with any panel named twice kept only where it's first.
    pub fn new(root: Dock) -> Self {
        let mut layout = DockLayout::from_parts(root, Vec::new(), Vec::new());
        let names: Vec<String> = layout.panels().into_iter().map(str::to_owned).collect();
        for (i, name) in names.iter().enumerate() {
            if names[..i].contains(name) {
                layout.remove_later(name);
            }
        }
        layout
    }

    fn from_parts(root: Dock, floating: Vec<Floating>, collapsed: Vec<Collapsed>) -> Self {
        DockLayout {
            root,
            floating,
            collapsed,
            defaults: PanelOptions::default(),
            options: BTreeMap::new(),
            locked: false,
            tab_menu: true,
            hidden_actions: Vec::new(),
        }
    }

    /// Takes out every copy of `name` after the first.
    fn remove_later(&mut self, name: &str) {
        fn later(d: &mut Dock, name: &str, seen: &mut bool) -> bool {
            match d {
                Dock::Stack { panels, current, .. } => {
                    let mut i = 0;
                    let mut removed = false;
                    while i < panels.len() {
                        if panels[i] == name {
                            if *seen {
                                panels.remove(i);
                                if i < *current || *current >= panels.len() {
                                    *current = current.saturating_sub(1);
                                }
                                removed = true;
                                continue;
                            }
                            *seen = true;
                        }
                        i += 1;
                    }
                    removed
                }
                Dock::Split { first, second, .. } => {
                    let a = later(first, name, seen);
                    let b = later(second, name, seen);
                    d.drop_empty_side();
                    a || b
                }
            }
        }
        let mut seen = false;
        later(&mut self.root, name, &mut seen);
        for f in &mut self.floating {
            later(&mut f.dock, name, &mut seen);
        }
        self.floating.retain(|f| !f.dock.is_empty());
    }

    /// The dock, the floating windows' docks and the hidden stacks, in the order their panels are counted.
    fn docks(&self) -> impl Iterator<Item = &Dock> {
        std::iter::once(&self.root)
            .chain(self.floating.iter().map(|f| &f.dock))
            .chain(self.collapsed.iter().map(|c| &c.dock))
    }

    /// The stack `panel` is in, docked, floating or hidden.
    fn stack_of(&mut self, panel: &str) -> Option<&mut Dock> {
        if self.root.panels_has(panel) {
            return self.root.stack_of(panel);
        }
        if let Some(f) = self.floating.iter_mut().find(|f| f.dock.panels_has(panel)) {
            return f.dock.stack_of(panel);
        }
        self.collapsed.iter_mut().find_map(|c| c.dock.stack_of(panel))
    }

    /// The stack `panel` is in, docked, floating or hidden, to look at.
    pub fn stack_holding(&self, panel: &str) -> Option<&Dock> {
        self.docks().find_map(|d| d.stack_ref(panel))
    }

    /// Takes `panel` out wherever it is; a floating window or hidden stack left empty goes.
    fn take_out(&mut self, panel: &str) -> bool {
        let found = self.root.remove(panel)
            || self.floating.iter_mut().any(|f| f.dock.remove(panel))
            || self.collapsed.iter_mut().any(|c| c.dock.remove(panel));
        self.floating.retain(|f| !f.dock.is_empty());
        self.collapsed.retain(|c| !c.dock.is_empty());
        found
    }

    /// The layout's root, to draw.
    pub fn root(&self) -> &Dock {
        &self.root
    }

    /// The layout's root, for a front end to store what the user changed (a split's fraction, a stack's tab).
    pub fn root_mut(&mut self) -> &mut Dock {
        &mut self.root
    }

    /// The floating windows, bottom to top.
    pub fn floating(&self) -> &[Floating] {
        &self.floating
    }

    /// The floating windows, for a front end to store where the user moved one, or what changed in it.
    pub fn floating_mut(&mut self) -> &mut [Floating] {
        &mut self.floating
    }

    /// Every panel, left to right and top to bottom: the docked ones, each floating window's, then each hidden
    /// stack's.
    pub fn panels(&self) -> Vec<&str> {
        let mut out = Vec::new();
        for d in self.docks() {
            d.panels(&mut out);
        }
        out
    }

    /// The `n`th panel, counted as [`DockLayout::panels`] lists them.
    pub fn panel(&self, n: usize) -> Option<&str> {
        fn nth<'a>(d: &'a Dock, n: &mut usize) -> Option<&'a str> {
            match d {
                Dock::Stack { panels, .. } => {
                    let found = panels.get(*n).map(String::as_str);
                    *n = n.saturating_sub(panels.len());
                    found
                }
                Dock::Split { first, second, .. } => nth(first, n).or_else(|| nth(second, n)),
            }
        }
        let mut n = n;
        self.docks().find_map(|d| nth(d, &mut n))
    }

    /// Whether `panel` is docked, floating or hidden anywhere.
    pub fn contains(&self, panel: &str) -> bool {
        self.docks().any(|d| d.panels_has(panel))
    }

    /// Whether `panel` is in a floating window.
    pub fn is_floating(&self, panel: &str) -> bool {
        self.floating.iter().any(|f| f.dock.panels_has(panel))
    }

    /// Shows `panel` in its stack; false if it isn't in the layout. A locked layout still shows any of its tabs.
    pub fn select(&mut self, panel: &str) -> bool {
        match self.stack_of(panel) {
            Some(Dock::Stack { panels, current, .. }) => {
                *current = panels.iter().position(|p| p == panel).expect("the stack holds it");
                true
            }
            _ => false,
        }
    }

    /// Takes `panel` out, whatever its options say: the app's own call (the user's close is
    /// [`DockLayout::close`]). A stack left empty goes, and its split or floating window with it. False if it
    /// isn't in the layout.
    pub fn remove(&mut self, panel: &str) -> bool {
        self.take_out(panel)
    }

    /// Floats `panel` in a window of its own, `w` by `h` pixels (at least [`FLOAT_MIN`]) with its top left `x`, `y`
    /// from the dock's, on top of the others. A panel that's docked or floating elsewhere moves (its window in its
    /// stack's group); one that isn't is added. False, changing nothing, when the layout is locked or the panel
    /// may not float or move.
    pub fn float(&mut self, panel: &str, x: f32, y: f32, w: f32, h: f32) -> bool {
        let o = self.options(panel);
        let here = self.contains(panel);
        if self.locked || !o.floatable || (here && !o.movable) {
            return false;
        }
        let group = match self.stack_holding(panel) {
            Some(d) => d.group().map(str::to_owned),
            None => o.groups.first().cloned(),
        };
        self.take_out(panel);
        self.floating.push(Floating {
            x,
            y,
            w: w.max(FLOAT_MIN.0),
            h: h.max(FLOAT_MIN.1),
            dock: Dock::Stack {
                panels: vec![panel.to_owned()],
                current: 0,
                group,
            },
        });
        true
    }

    /// Puts floating window `i` on top of the others: false if it's on top already or isn't there.
    pub fn raise(&mut self, i: usize) -> bool {
        if i + 1 >= self.floating.len() {
            return false;
        }
        let f = self.floating.remove(i);
        self.floating.push(f);
        true
    }

    /// Docks `panel` into the dock when nothing is docked there (every panel floating, hidden or closed): false,
    /// changing nothing, when something is, or the layout is locked, or the panel may not move or go in the
    /// dock's group.
    pub fn dock_alone(&mut self, panel: &str) -> bool {
        if !self.root.is_empty() || !self.may_enter(panel, self.root.group()) {
            return false;
        }
        let group = self.root.group().map(str::to_owned);
        self.take_out(panel);
        self.root = Dock::Stack {
            panels: vec![panel.to_owned()],
            current: 0,
            group,
        };
        true
    }

    /// Docks floating or hidden `panel` back into the dock: as a tab of the first stack whose group takes it, or
    /// alone when nothing's docked. False, changing nothing, when it's docked already, no stack takes it, or the
    /// layout is locked.
    pub fn dock_back(&mut self, panel: &str) -> bool {
        if self.locked || self.root.panels_has(panel) || !self.contains(panel) {
            return false;
        }
        if self.root.is_empty() {
            return self.dock_alone(panel);
        }
        let o = self.options(panel).clone();
        let beside = match self.root.first_stack(&|d| o.allows(d.group())) {
            Some(Dock::Stack { panels, .. }) => panels[0].clone(),
            _ => return false,
        };
        self.dock(panel, &beside, DropZone::Center)
    }

    /// Docks `panel` by the stack `beside` is in, where `zone` says: as its tab (shown), or splitting it, on that
    /// side, half and half, the new stack in the same group. A panel that's docked or floating elsewhere moves;
    /// one that isn't is added. False, changing nothing, when `beside` isn't docked or floating or is `panel`, or
    /// the layout is locked, or `panel` may not move or go in that stack's group.
    pub fn dock(&mut self, panel: &str, beside: &str, zone: DropZone) -> bool {
        if panel == beside || !self.contains(beside) || self.collapsed_holding(beside).is_some() {
            return false;
        }
        let same = self.stack_holding(beside).is_some_and(|d| d.panels_has(panel));
        let group = self.stack_holding(beside).and_then(Dock::group).map(str::to_owned);
        let ok = if same && zone == DropZone::Center {
            !self.locked
        } else {
            self.may_enter(panel, group.as_deref())
        };
        if !ok {
            return false;
        }
        self.take_out(panel);
        let stack = self.stack_of(beside).expect("what it docks beside stays");
        if zone == DropZone::Center {
            if let Dock::Stack { panels, current, .. } = stack {
                panels.push(panel.to_owned());
                *current = panels.len() - 1;
            }
            return true;
        }
        let new = Dock::Stack {
            panels: vec![panel.to_owned()],
            current: 0,
            group,
        };
        let old = std::mem::take(stack);
        let vertical = matches!(zone, DropZone::Top | DropZone::Bottom);
        let (first, second) = if matches!(zone, DropZone::Left | DropZone::Top) {
            (new, old)
        } else {
            (old, new)
        };
        *stack = Dock::split(vertical, 0.5, first, second);
        true
    }

    /// Puts `panel` among the tabs of the stack `beside` is in, at `index` (counted without `panel`), shown: a tab
    /// dragged along its own strip, or onto another stack's. A panel that's docked elsewhere moves; one that isn't
    /// is added. False, changing nothing, when `beside` isn't docked, or is `panel` alone in its stack, or `panel`
    /// is already there, or the layout is locked, or `panel` may not move along its strip (reorderable) or to
    /// another stack (movable, and in its group).
    pub fn dock_at(&mut self, panel: &str, beside: &str, index: usize) -> bool {
        if self.collapsed_holding(beside).is_some() {
            return false;
        }
        let (anchor, group) = match self.stack_of(beside) {
            Some(Dock::Stack { panels, group, .. }) => match panels.iter().find(|p| *p != panel) {
                Some(a) => (a.clone(), group.clone()),
                None => return false,
            },
            _ => return false,
        };
        let o = self.options(panel).clone();
        // Already there: nothing moves, and it's shown.
        if let Some(Dock::Stack { panels, .. }) = self.stack_of(panel)
            && panels.contains(&anchor)
        {
            let from = panels.iter().position(|p| p == panel).expect("its stack holds it");
            if index.min(panels.len() - 1) == from {
                self.select(panel);
                return false;
            }
            if self.locked || !o.reorderable {
                return false;
            }
        } else if !self.may_enter(panel, group.as_deref()) {
            return false;
        }
        self.take_out(panel);
        if let Some(Dock::Stack { panels, current, .. }) = self.stack_of(&anchor) {
            let at = index.min(panels.len());
            panels.insert(at, panel.to_owned());
            *current = at;
        }
        true
    }

    /// Adds `panel` to the first stack (the top left) whose group takes it, shown, if it isn't in the layout yet:
    /// false when it is, or no stack takes it.
    pub fn add(&mut self, panel: &str) -> bool {
        if self.contains(panel) {
            return false;
        }
        let o = self.options(panel).clone();
        match self.root.first_stack(&|d| o.allows(d.group())) {
            Some(Dock::Stack { panels, current, .. }) => {
                panels.push(panel.to_owned());
                *current = panels.len() - 1;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests;
