//! The frame of a tool's window: the app, split panes, panels, tabs, toolbars, the status bar and tooltips.

use std::fmt::Write as _;

use crate::{Kind, Response, Ui, mix, shown_part};

/// How small, in pixels, a split pane can be dragged.
const MIN_PANE: f32 = 40.0;

/// How many frames the pointer rests on a widget before its tooltip shows.
const TOOLTIP_FRAMES: u64 = 30;

/// Mixed into a widget's id to make the id of its tooltip.
const TOOLTIP: u64 = 0x7001_7139;

impl Ui<'_> {
    /// An app's frame, filling the view: build its menu bar, toolbar, panes and status bar in it, top to bottom.
    #[track_caller]
    pub fn app<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::App, None);
        self.inside(s, build)
    }

    /// Two panes side by side, `first` on the left taking `fraction` (0 to 1) of the width, with a bar between
    /// them that's dragged to change it.
    #[track_caller]
    pub fn split_h<A, B>(
        &mut self,
        id: &str,
        fraction: &mut f32,
        first: impl FnOnce(&mut Self) -> A,
        second: impl FnOnce(&mut Self) -> B,
    ) -> (A, B) {
        self.split(id, false, fraction, first, second)
    }

    /// Two panes one over the other, `first` on top taking `fraction` (0 to 1) of the height.
    #[track_caller]
    pub fn split_v<A, B>(
        &mut self,
        id: &str,
        fraction: &mut f32,
        first: impl FnOnce(&mut Self) -> A,
        second: impl FnOnce(&mut Self) -> B,
    ) -> (A, B) {
        self.split(id, true, fraction, first, second)
    }

    #[track_caller]
    fn split<A, B>(
        &mut self,
        id: &str,
        vertical: bool,
        fraction: &mut f32,
        first: impl FnOnce(&mut Self) -> A,
        second: impl FnOnce(&mut Self) -> B,
    ) -> (A, B) {
        let s = self.widget(Kind::Split, Some(id));
        let node = self.slot(s).node;
        self.doc.set_class(node, "v", vertical);
        let rect = self.doc.drawn_rect(node);
        self.inside(s, |ui| {
            let p = ui.widget(Kind::Pane, None);
            let pane = ui.slot(p).node;
            ui.doc.set_class(pane, "first", true);
            let a = ui.inside(p, first);
            let bar = ui.widget(Kind::Splitter, None);
            let slot = ui.slot(bar);
            let (bar_node, held, input) = (slot.node, slot.held, slot.input);
            if let (Some(at), Some(r)) = (input.drag.or(input.press), rect) {
                let (pos, start, len) = if vertical { (at.1, r.y, r.h) } else { (at.0, r.x, r.w) };
                if len > 2.0 * MIN_PANE {
                    let f = ((pos - start) / len).clamp(MIN_PANE / len, 1.0 - MIN_PANE / len);
                    *fraction = f;
                }
            }
            ui.doc.set_class(bar_node, "held", held);
            let f = (fraction.clamp(0.0, 1.0) * 1000.0).round() / 10.0;
            if ui.slot(p).shown != f {
                ui.cx.slots[p as usize].shown = f;
                let mut buf = std::mem::take(&mut ui.cx.scratch);
                buf.clear();
                _ = write!(buf, "flex-basis: {f}%");
                ui.doc.set_attr(pane, "style", Some(&buf));
                ui.cx.scratch = buf;
            }
            let q = ui.widget(Kind::Pane, None);
            let pane = ui.slot(q).node;
            ui.doc.set_class(pane, "second", true);
            let b = ui.inside(q, second);
            (a, b)
        })
    }

    /// A docked panel: a title strip, and a body that scrolls, which `build` builds.
    #[track_caller]
    pub fn panel<R>(&mut self, title: &str, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::Panel, Some(title));
        self.set_label(s, shown_part(title));
        self.inside(s, build)
    }

    /// A strip of tabs, one for each of `labels`, setting `current` to the index of the one clicked. Build the
    /// chosen tab's content after it.
    #[track_caller]
    pub fn tabs<S: AsRef<str>>(&mut self, id: &str, labels: &[S], current: &mut usize) -> Response {
        let s = self.widget(Kind::Tabs, Some(id));
        let mut changed = false;
        self.inside(s, |ui| {
            for (i, label) in labels.iter().enumerate() {
                let label = label.as_ref();
                ui.id(i);
                let t = ui.widget(Kind::Tab, Some(label));
                ui.set_label(t, shown_part(label));
                if ui.slot(t).input.clicks > 0 && *current != i {
                    *current = i;
                    changed = true;
                }
            }
        });
        // The chosen tab's class follows `current`, however it changed.
        for i in 0..self.slot(s).children.len() {
            let node = self.slot(self.slot(s).children[i]).node;
            self.doc.set_class(node, "on", i == *current);
        }
        self.response(s, false, changed)
    }

    /// A toolbar: [`Ui::tool`]s and [`Ui::tool_separator`]s side by side.
    #[track_caller]
    pub fn toolbar<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::Toolbar, None);
        self.inside(s, build)
    }

    /// A toolbar's button, shown pressed while `on`: give it an icon with [`Ui::icon`] first, and a label of
    /// `"##name"` to show the icon alone.
    #[track_caller]
    pub fn tool(&mut self, label: &str, on: bool) -> Response {
        let s = self.widget(Kind::Tool, Some(label));
        self.set_label(s, shown_part(label));
        let node = self.slot(s).node;
        self.doc.set_class(node, "on", on);
        let clicked = self.slot(s).input.clicks > 0;
        self.response(s, clicked, false)
    }

    /// A line between a toolbar's tools.
    #[track_caller]
    pub fn tool_separator(&mut self) {
        self.widget(Kind::ToolSeparator, None);
    }

    /// A status bar along the bottom of an [`Ui::app`]: its texts side by side.
    #[track_caller]
    pub fn status_bar<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::StatusBar, None);
        self.inside(s, build)
    }

    /// A tooltip of `text` for a widget ([`Response`]), shown under it once the pointer has rested on it a moment.
    #[track_caller]
    pub fn tooltip(&mut self, of: &Response, text: &str) {
        let (frame, hovered) = (self.cx.frame, of.hovered);
        let target = self.cx.by_node.get(&of.node).map_or(0, |&(s, _)| self.slot(s).id);
        self.cx.pending_id = Some(mix(target, TOOLTIP));
        let s = self.widget(Kind::Tooltip, None);
        self.set_label(s, text);
        let node = self.slot(s).node;
        let st = self.stored(s);
        if !hovered {
            st.since = 0;
        } else if st.since == 0 {
            st.since = frame;
        }
        let shown = hovered && frame >= st.since + TOOLTIP_FRAMES;
        self.doc.set_class(node, "open", shown);
        if shown && let Some(r) = self.doc.drawn_rect(of.node) {
            self.place_popup(node, (r.x, r.y + r.h + 4.0), r.h + 8.0);
        }
    }
}
