//! The frame of a tool's window: the app, split panes, panels, tabs, toolbars, the status bar, tooltips and
//! property grids.

use std::cell::Cell;
use std::fmt::Write as _;

use sprig_bind::Var;
use sprig_components::{self as c, TOOLTIP_FRAMES, place_popup, set_icon, split_fraction, split_percent};
use sprig_document::{Document, ElementState, EventKind, NodeId};

use crate::basic::set_label;
use crate::{Reply, Ui};

impl Ui {
    /// An app's frame, filling the view: build its menu bar, toolbar, panes and status bar in it, top to bottom.
    pub fn app(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::APP).node
    }

    /// Two panes side by side, returned to build them in: the first on the left taking `fraction` (0 to 1) of the
    /// width, with a bar between them that's dragged to change it.
    pub fn split_h(&mut self, doc: &mut Document, parent: NodeId, fraction: &Var<f32>) -> (NodeId, NodeId) {
        self.split(doc, parent, false, fraction)
    }

    /// Two panes one over the other, returned to build them in: the first on top taking `fraction` (0 to 1) of the
    /// height.
    pub fn split_v(&mut self, doc: &mut Document, parent: NodeId, fraction: &Var<f32>) -> (NodeId, NodeId) {
        self.split(doc, parent, true, fraction)
    }

    fn split(&mut self, doc: &mut Document, parent: NodeId, vertical: bool, fraction: &Var<f32>) -> (NodeId, NodeId) {
        let split = self.component(doc, parent, &c::SPLIT).node;
        if vertical {
            doc.set_class(split, "v", true);
        }
        let first = self.component(doc, split, &c::PANE).node;
        doc.set_class(first, "first", true);
        let bar = self.component(doc, split, &c::SPLITTER).node;
        let second = self.component(doc, split, &c::PANE).node;
        doc.set_class(second, "second", true);
        // The first pane's share.
        let f = fraction.clone();
        let mut buf = String::new();
        self.effect(doc, move |doc| {
            buf.clear();
            _ = write!(buf, "flex-basis: {}%", split_percent(f.get()));
            doc.set_attr(first, "style", Some(&buf));
        });
        let held = self.var(false);
        let h = held.clone();
        self.bind_class(doc, bar, "held", move || h.get());
        let f = fraction.clone();
        self.on(bar, move |doc, e| {
            let (x, y) = match e.kind {
                EventKind::Press { x, y } => {
                    held.set(true);
                    (x, y)
                }
                EventKind::Drag { x, y } if held.peek() => (x, y),
                EventKind::Release => {
                    held.set(false);
                    return Reply::Unhandled;
                }
                _ => return Reply::Unhandled,
            };
            if let (Some((across, down)), Some(r)) = (doc.fraction_in(split, x, y), doc.element_rect(split)) {
                let (at, len) = if vertical { (down, r.h) } else { (across, r.w) };
                if let Some(share) = split_fraction(at, len) {
                    f.set(share);
                }
            }
            Reply::Handled
        });
        (first, second)
    }

    /// A pane that fills the room it's given, outside a split: returns it, to build in.
    pub fn pane(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::PANE).node
    }

    /// A docked panel: a title strip, and a body that scrolls, which this returns to build in.
    pub fn panel(&mut self, doc: &mut Document, parent: NodeId, title: &str) -> NodeId {
        let made = self.component(doc, parent, &c::PANEL);
        set_label(doc, &made, title);
        made.body.expect("a panel has a body")
    }

    /// A strip of tabs, one for each of `labels`, setting `current` to the index of the one clicked. Build the
    /// tabs' content after it ([`Ui::show_if`] on `current`).
    pub fn tabs<S: AsRef<str>>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        labels: &[S],
        current: &Var<usize>,
    ) -> NodeId {
        let strip = self.component(doc, parent, &c::TABS).node;
        for (i, label) in labels.iter().enumerate() {
            let made = self.component(doc, strip, &c::TAB);
            set_label(doc, &made, label.as_ref());
            let c = current.clone();
            self.bind_class(doc, made.node, "on", move || c.get() == i);
            let c = current.clone();
            self.on_click(made.node, move |_| c.set(i));
        }
        strip
    }

    /// A toolbar: build its [`Ui::tool`]s and [`Ui::tool_separator`]s in it, side by side.
    pub fn toolbar(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::TOOLBAR).node
    }

    /// Gives the next tool or tree item an icon: a short text, a glyph of the page's font, or an inline `<svg>`'s
    /// markup, such as one of [`sprig_components::icons`].
    pub fn icon(&mut self, icon: &str) -> &mut Self {
        self.icon = Some(icon.to_owned());
        self
    }

    /// Shows the icon [`Ui::icon`] gave, if it gave one, in `made`'s icon part.
    pub(crate) fn take_icon(&mut self, doc: &mut Document, made: &c::Made) {
        if let (Some(icon), Some(part)) = (self.icon.take(), made.icon) {
            set_icon(doc, part, &icon);
            doc.set_class(made.node, "with-icon", true);
        }
    }

    /// A toolbar's button, shown pressed while `on` returns true, running `click` when it's clicked: give it an
    /// icon with [`Ui::icon`] first, and an empty label to show the icon alone.
    pub fn tool(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        on: impl FnMut() -> bool + 'static,
        click: impl FnMut(&mut Document) + 'static,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::TOOL);
        set_label(doc, &made, label);
        self.take_icon(doc, &made);
        self.bind_class(doc, made.node, "on", on);
        self.on_click(made.node, click);
        made.node
    }

    /// A line between a toolbar's tools.
    pub fn tool_separator(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::TOOL_SEPARATOR).node
    }

    /// A status bar along the bottom of an [`Ui::app`]: build its texts in it, side by side.
    pub fn status_bar(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::STATUS_BAR).node
    }

    /// A tooltip of `text` for element `of`, put in `parent`: shown under `of` once the pointer has rested on it
    /// for [`TOOLTIP_FRAMES`] updates.
    pub fn tooltip(&mut self, doc: &mut Document, parent: NodeId, of: NodeId, text: &str) -> NodeId {
        let made = self.component(doc, parent, &c::TOOLTIP);
        set_label(doc, &made, text);
        let node = made.node;
        let shown = self.var(false);
        let s = shown.clone();
        self.bind_class(doc, node, "open", move || s.get());
        let rested = Cell::new(0u32);
        self.tick(move |doc| {
            let hovered = doc
                .tree()
                .get(of)
                .is_some_and(|n| n.state.contains(ElementState::HOVER));
            if !hovered {
                rested.set(0);
                if shown.peek() {
                    shown.set(false);
                }
                return;
            }
            rested.set(rested.get().saturating_add(1));
            if rested.get() >= TOOLTIP_FRAMES {
                if !shown.peek() {
                    shown.set(true);
                }
                if let Some(r) = doc.drawn_rect(of) {
                    place_popup(doc, node, (r.x, r.y + r.h + 4.0), r.h + 8.0);
                }
            }
        });
        node
    }

    /// A property grid: build its [`Ui::prop`]s and [`Ui::prop_group`]s in it, one under another, names in one
    /// column and what edits them in the other.
    pub fn props(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::PROPS).node
    }

    /// A property grid's row named `name`: returns where what edits it goes (a [`Ui::drag`], a [`Ui::checkbox`],
    /// a [`Ui::combo`]... with an empty label, since the row names it).
    pub fn prop(&mut self, doc: &mut Document, parent: NodeId, name: &str) -> NodeId {
        let made = self.component(doc, parent, &c::PROP);
        set_label(doc, &made, name);
        made.body.expect("a property has a value")
    }

    /// A group of a property grid's rows under a header that closes and opens it, open while `open` is: returns
    /// where its rows go.
    pub fn prop_group(&mut self, doc: &mut Document, parent: NodeId, name: &str, open: &Var<bool>) -> NodeId {
        self.fold(doc, parent, &c::PROP_GROUP, name, open)
    }
}
