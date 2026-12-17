//! The basic widgets: text, buttons, checkboxes, radio buttons, sliders, progress bars, fields, containers,
//! windows, collapsing sections and plots.

use std::cell::Cell;
use std::fmt::{Display, Write as _};
use std::ops::RangeInclusive;

use sprig_bind::Var;
use sprig_components::{self as c, Component, Made};
use sprig_document::{Document, EventKind, NodeId, TextInputHints, Translate};

use crate::{Grab, Reply, Ui};

impl Ui {
    // Widgets.

    /// A paragraph showing what `text` returns, kept in step with the values it reads.
    #[track_caller]
    pub fn text<D: Display>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        text: impl FnMut() -> D + 'static,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::TEXT);
        self.bind_text(doc, made.node, text);
        made.node
    }

    /// A paragraph showing what `write` writes into the text it's given (empty, and kept between runs).
    #[track_caller]
    pub fn text_with(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        write: impl FnMut(&mut String) + 'static,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::TEXT);
        self.bind_text_with(doc, made.node, write);
        made.node
    }

    /// A paragraph of `text` that doesn't change.
    #[track_caller]
    pub fn label(&mut self, doc: &mut Document, parent: NodeId, text: &str) -> NodeId {
        let made = self.component(doc, parent, &c::TEXT);
        set_label(doc, &made, text);
        made.node
    }

    /// A button that runs `click` when it's activated.
    #[track_caller]
    pub fn button(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        click: impl FnMut(&mut Document) + 'static,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::BUTTON);
        set_label(doc, &made, label);
        self.on_click(made.node, click);
        made.node
    }

    /// A checkbox showing `value`, which a click flips.
    #[track_caller]
    pub fn checkbox(&mut self, doc: &mut Document, parent: NodeId, label: &str, value: &Var<bool>) -> NodeId {
        let made = self.component(doc, parent, &c::CHECKBOX);
        set_label(doc, &made, label);
        let v = value.clone();
        self.bind_class(doc, made.node, "on", move || v.get());
        let v = value.clone();
        self.on_click(made.node, move |_| v.update(|on| *on = !*on));
        made.node
    }

    /// A radio button, chosen while `value` is `this`; a click makes it so.
    #[track_caller]
    pub fn radio<T: Clone + PartialEq + 'static>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<T>,
        this: T,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::RADIO);
        set_label(doc, &made, label);
        let (v, t) = (value.clone(), this.clone());
        self.bind_class(doc, made.node, "on", move || v.with(|v| *v == t));
        let v = value.clone();
        self.on_click(made.node, move |_| v.set(this.clone()));
        made.node
    }

    /// A slider showing `value` in `range`, which a press or a drag on its track sets.
    #[track_caller]
    pub fn slider(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<f32>,
        range: RangeInclusive<f32>,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::SLIDER);
        set_label(doc, &made, label);
        let (lo, hi) = (*range.start(), *range.end());
        let span = hi - lo;
        let (fill, rail, shown) = (made.fill, made.rail, made.value);
        let v = value.clone();
        let mut buf = String::new();
        self.effect(doc, move |doc| {
            let value = v.get();
            let t = if span > 0.0 {
                ((value - lo) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            set_shift(doc, fill, t * 100.0);
            set_shift(doc, rail, t * 100.0);
            if let Some(n) = shown {
                buf.clear();
                _ = write!(buf, "{value:.2}");
                doc.set_text(n, &buf);
            }
        });
        if let Some(track) = made.handle {
            let v = value.clone();
            let held = Cell::new(false);
            self.on(track, move |doc, e| {
                let (x, y) = match e.kind {
                    EventKind::Press { x, y } => {
                        held.set(true);
                        (x, y)
                    }
                    EventKind::Drag { x, y } if held.get() => (x, y),
                    EventKind::Release => {
                        held.set(false);
                        return Reply::Unhandled;
                    }
                    _ => return Reply::Unhandled,
                };
                if let Some((t, _)) = doc.fraction_in(track, x, y) {
                    v.set(lo + t * span);
                }
                Reply::Handled
            });
        }
        made.node
    }

    /// A progress bar, what `fraction` returns (0 to 1) of the way along.
    #[track_caller]
    pub fn progress(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        mut fraction: impl FnMut() -> f32 + 'static,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::PROGRESS);
        let (fill, shown) = (made.fill, made.value);
        let mut buf = String::new();
        self.effect(doc, move |doc| {
            let t = fraction().clamp(0.0, 1.0);
            set_shift(doc, fill, t * 100.0);
            if let Some(n) = shown {
                buf.clear();
                _ = write!(buf, "{:.0}%", t * 100.0);
                doc.set_text(n, &buf);
            }
        });
        made.node
    }

    /// A labeled text field bound to `value` both ways.
    #[track_caller]
    pub fn field(&mut self, doc: &mut Document, parent: NodeId, label: &str, value: &Var<String>) -> NodeId {
        self.text_field(doc, parent, label, value, &c::FIELD)
    }

    /// A labeled multiline text field bound both ways. Enter inserts a line break.
    /// Resize it with CSS on `.sp-textarea` (four control rows tall by default).
    #[track_caller]
    pub fn textarea(&mut self, doc: &mut Document, parent: NodeId, label: &str, value: &Var<String>) -> NodeId {
        self.text_field(doc, parent, label, value, &c::TEXTAREA)
    }

    #[track_caller]
    fn text_field(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<String>,
        component: &Component,
    ) -> NodeId {
        let made = self.component(doc, parent, component);
        set_label(doc, &made, label);
        let input = made.body.expect("a field has an input");
        self.take_hints(doc, input);
        let b = self.binds.input(doc, input, value);
        self.keep(b);
        made.node
    }

    /// Gives the next text field ([`Ui::field`], [`Ui::textarea`], [`Ui::search`]) the keyboard `hints` say: the
    /// keys Sprig's on-screen keyboard and a system keyboard show, its Enter key, capitalizing and correcting.
    /// [`Document::set_input_hints`] changes them later, on the field's `input`.
    pub fn input_hints(&mut self, hints: TextInputHints) -> &mut Self {
        self.hints = Some(hints);
        self
    }

    /// Gives text field `field` the hints [`Ui::input_hints`] gave, if it gave any.
    pub(crate) fn take_hints(&mut self, doc: &mut Document, field: NodeId) {
        if let Some(h) = self.hints.take() {
            doc.set_input_hints(field, h);
        }
    }

    /// A line between things.
    #[track_caller]
    pub fn separator(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::SEPARATOR).node
    }

    /// Empty space.
    #[track_caller]
    pub fn space(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::SPACE).node
    }

    /// A container of children side by side: returns it, to build them in.
    #[track_caller]
    pub fn row(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::ROW).node
    }

    /// A container of children one under another: returns it, to build them in.
    #[track_caller]
    pub fn group(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::GROUP).node
    }

    /// A container of children in a grid (set its columns with a style): returns it, to build them in.
    #[track_caller]
    pub fn grid(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::GRID).node
    }

    /// A window titled `title`, dragged by its title bar: returns its body, to build its content in.
    #[track_caller]
    pub fn window(&mut self, doc: &mut Document, parent: NodeId, title: &str) -> NodeId {
        let made = self.component(doc, parent, &c::WINDOW);
        set_label(doc, &made, title);
        let k = self.windows as f32;
        self.windows += 1;
        let pos = self.var((20.0 + 30.0 * k, 20.0 + 30.0 * k));
        let (node, p) = (made.node, pos.clone());
        self.effect(doc, move |doc| {
            doc.set_translate(node, Some(p.get()));
        });
        if let Some(bar) = made.handle {
            let grab: Cell<Grab> = Cell::new(None);
            self.on(bar, move |_, e| match e.kind {
                EventKind::Press { x, y } => {
                    grab.set(Some(((x, y), pos.peek())));
                    Reply::Handled
                }
                EventKind::Drag { x, y } => match grab.get() {
                    Some((from, at)) => {
                        pos.set((at.0 + x - from.0, at.1 + y - from.1));
                        Reply::Handled
                    }
                    None => Reply::Unhandled,
                },
                EventKind::Release => {
                    grab.set(None);
                    Reply::Unhandled
                }
                _ => Reply::Unhandled,
            });
        }
        made.body.expect("a window has a body")
    }

    /// A section with a header that opens and closes it, open while `open` is: returns its content, to build it
    /// in (it's built once, and shown while open).
    #[track_caller]
    pub fn collapse(&mut self, doc: &mut Document, parent: NodeId, label: &str, open: &Var<bool>) -> NodeId {
        self.fold(doc, parent, &c::COLLAPSE, label, open)
    }

    /// A tree node: a section as [`Ui::collapse`]'s, indented.
    #[track_caller]
    pub fn tree(&mut self, doc: &mut Document, parent: NodeId, label: &str, open: &Var<bool>) -> NodeId {
        self.fold(doc, parent, &c::TREE, label, open)
    }

    #[track_caller]
    pub(crate) fn fold(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        component: &Component,
        label: &str,
        open: &Var<bool>,
    ) -> NodeId {
        let made = self.component(doc, parent, component);
        set_label(doc, &made, label);
        let o = open.clone();
        self.bind_class(doc, made.node, "open", move || o.get());
        if let Some(head) = made.handle {
            let o = open.clone();
            self.on_click(head, move |_| o.update(|open| *open = !*open));
        }
        made.body.expect("a collapsing section has content")
    }

    /// A line plot of `values`, scaled to fit.
    #[track_caller]
    pub fn plot(&mut self, doc: &mut Document, parent: NodeId, label: &str, values: &Var<Vec<f32>>) -> NodeId {
        let made = self.component(doc, parent, &c::PLOT);
        set_label(doc, &made, label);
        let (line, v) = (made.fill, values.clone());
        let mut buf = String::new();
        self.effect(doc, move |doc| {
            let Some(line) = line else { return };
            buf.clear();
            v.with(|values| points(values, &mut buf));
            doc.set_attr(line, "points", Some(buf.trim_end()));
        });
        made.node
    }
}

/// Sets a widget's label to `text`: one left empty is hidden, with the class `nolabel`.
#[track_caller]
pub(crate) fn set_label(doc: &mut Document, made: &Made, text: &str) {
    if let Some(l) = made.label {
        doc.set_text(l, text);
        if text.is_empty() {
            doc.set_class(made.node, "nolabel", true);
        }
    }
}

/// Moves `node` right by `percent` of its width, painted alone: no style text, nothing restyled. (A fill starts a
/// whole width left, in the theme.)
#[track_caller]
pub(crate) fn set_shift(doc: &mut Document, node: Option<NodeId>, percent: f32) {
    let Some(n) = node else { return };
    doc.set_offset(n, Some(Translate::percent(percent, 0.0)));
}

/// A polyline's points for `values`, scaled to fit a 100 by 32 box.
fn points(values: &[f32], buf: &mut String) {
    let (lo, hi) = values.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
        (lo.min(v), hi.max(v))
    });
    let range = if hi > lo { hi - lo } else { 1.0 };
    let step = if values.len() > 1 {
        100.0 / (values.len() - 1) as f32
    } else {
        0.0
    };
    for (i, &v) in values.iter().enumerate() {
        let y = 31.0 - (v - lo) / range * 30.0;
        _ = write!(buf, "{:.1},{:.1} ", i as f32 * step, y);
    }
}
