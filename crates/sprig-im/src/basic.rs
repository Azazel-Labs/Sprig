//! The basic widgets: text, buttons, checkboxes, sliders, fields, containers, windows and sections.

use std::fmt::{Display, Write as _};
use std::ops::RangeInclusive;

use sprig_document::NodeId;

use crate::{Kind, Response, Stored, Ui, hash_str, shown_part};

impl Ui<'_> {
    /// A line of text: `ui.text("hello")`, or `ui.text(format_args!("{fps} fps"))` without allocating.
    #[track_caller]
    pub fn text(&mut self, text: impl Display) -> Response {
        let s = self.widget(Kind::Text, None);
        self.set_shown(self.slot(s).label, text);
        self.response(s, false, false)
    }

    /// A button: [`Response::clicked`] when it's activated.
    #[track_caller]
    pub fn button(&mut self, label: &str) -> Response {
        let s = self.widget(Kind::Button, Some(label));
        self.set_label(s, shown_part(label));
        let clicked = self.slot(s).input.clicks > 0;
        self.response(s, clicked, false)
    }

    /// A checkbox for `value`, which a click turns over.
    #[track_caller]
    pub fn checkbox(&mut self, label: &str, value: &mut bool) -> Response {
        let s = self.widget(Kind::Check, Some(label));
        self.set_label(s, shown_part(label));
        let flips = self.slot(s).input.clicks;
        if flips % 2 == 1 {
            *value = !*value;
        }
        self.show_flag(s, "on", *value);
        self.response(s, flips > 0, flips % 2 == 1)
    }

    /// A radio button that sets `current` to `value`, shown on while they're equal.
    #[track_caller]
    pub fn radio<T: PartialEq>(&mut self, label: &str, current: &mut T, value: T) -> Response {
        let s = self.widget(Kind::Radio, Some(label));
        self.set_label(s, shown_part(label));
        let clicked = self.slot(s).input.clicks > 0;
        let changed = clicked && *current != value;
        let on = changed || *current == value;
        if changed {
            *current = value;
        }
        self.show_flag(s, "on", on);
        self.response(s, clicked, changed)
    }

    /// A slider for `value` in `range`: pressing or dragging on its track sets it.
    #[track_caller]
    pub fn slider(&mut self, label: &str, value: &mut f32, range: RangeInclusive<f32>) -> Response {
        let s = self.widget(Kind::Slider, Some(label));
        self.set_label(s, shown_part(label));
        let (lo, hi) = (*range.start(), *range.end());
        let span = hi - lo;
        let slot = self.slot(s);
        let mut changed = false;
        if let Some((x, y)) = slot.input.drag.or(slot.input.press)
            && let Some((t, _)) = slot.handle.and_then(|track| self.doc.fraction_in(track, x, y))
        {
            let v = lo + t * span;
            changed = v != *value;
            *value = v;
        }
        let t = if span > 0.0 {
            ((*value - lo) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if self.slot(s).shown != t {
            self.cx.slots[s as usize].shown = t;
            let (fill, rail) = (self.slot(s).fill, self.slot(s).rail);
            self.set_shift(fill, t * 100.0);
            self.set_shift(rail, t * 100.0);
        }
        let v = *value;
        self.set_shown(self.slot(s).value, format_args!("{v:.2}"));
        self.response(s, false, changed)
    }

    /// A progress bar, `fraction` (0 to 1) of the way along.
    #[track_caller]
    pub fn progress(&mut self, fraction: f32) -> Response {
        let s = self.widget(Kind::Progress, None);
        let t = fraction.clamp(0.0, 1.0);
        if self.slot(s).shown != t {
            self.cx.slots[s as usize].shown = t;
            let fill = self.slot(s).fill;
            self.set_shift(fill, t * 100.0);
        }
        let percent = (t * 100.0).round();
        self.set_shown(self.slot(s).value, format_args!("{percent}%"));
        self.response(s, false, false)
    }

    /// A text field for `value`: typing in it changes `value`, and changing `value` changes what it shows.
    #[track_caller]
    pub fn input_text(&mut self, label: &str, value: &mut String) -> Response {
        self.text_field(Kind::Input, label, value)
    }

    /// A multiline text field bound both ways. Enter inserts a line break; it does not submit.
    /// Resize it with CSS on `.sp-textarea` (four control rows tall by default).
    #[track_caller]
    pub fn input_text_multiline(&mut self, label: &str, value: &mut String) -> Response {
        self.text_field(Kind::Textarea, label, value)
    }

    #[track_caller]
    fn text_field(&mut self, kind: Kind, label: &str, value: &mut String) -> Response {
        let hints = self.cx.pending_hints.take();
        let s = self.widget(kind, Some(label));
        self.set_label(s, shown_part(label));
        let field = self.slot(s).body.expect("a text field");
        self.apply_hints(s, field, hints);
        let edited = self.slot(s).input.edited;
        let typed = self.doc.value(field).unwrap_or("");
        let changed = edited && typed != value.as_str();
        if changed {
            value.clear();
            value.push_str(typed);
        } else if typed != value.as_str() {
            self.doc.set_value(field, value);
        }
        self.response(s, false, changed)
    }

    /// A line between widgets.
    #[track_caller]
    pub fn separator(&mut self) -> Response {
        let s = self.widget(Kind::Separator, None);
        self.response(s, false, false)
    }

    /// Empty space `height` pixels tall: what a list draws in place of the rows it leaves out.
    #[track_caller]
    pub fn space(&mut self, height: f32) -> Response {
        let s = self.widget(Kind::Space, None);
        let h = height.max(0.0);
        if self.slot(s).shown != h {
            self.cx.slots[s as usize].shown = h;
            let node = self.slot(s).node;
            let mut buf = std::mem::take(&mut self.cx.scratch);
            buf.clear();
            _ = write!(buf, "height: {h}px");
            self.doc.set_attr(node, "style", Some(&buf));
            self.cx.scratch = buf;
        }
        self.response(s, false, false)
    }

    /// Widgets side by side.
    #[track_caller]
    pub fn row<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::Row, None);
        self.inside(s, build)
    }

    /// Widgets one under another, as one item: a card in a grid, say.
    #[track_caller]
    pub fn group<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::Group, None);
        self.inside(s, build)
    }

    /// Widgets in a grid of `columns` equal columns, filled a row at a time.
    #[track_caller]
    pub fn grid<R>(&mut self, columns: u16, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::Grid, None);
        let n = f32::from(columns.max(1));
        if self.slot(s).shown != n {
            self.cx.slots[s as usize].shown = n;
            let node = self.slot(s).node;
            let mut buf = std::mem::take(&mut self.cx.scratch);
            buf.clear();
            _ = write!(buf, "grid-template-columns: repeat({n}, 1fr)");
            self.doc.set_attr(node, "style", Some(&buf));
            self.cx.scratch = buf;
        }
        self.inside(s, build)
    }

    /// A window with a title bar to drag it by, over the page; its widgets are built inside it.
    #[track_caller]
    pub fn window<R>(&mut self, title: &str, build: impl FnOnce(&mut Self) -> R) -> R {
        let at = self.cx.pending_at;
        let s = self.widget(Kind::Window, Some(title));
        self.set_label(s, shown_part(title));
        let slot = &self.cx.slots[s as usize];
        let (id, node, input) = (slot.id, slot.node, slot.input);
        let windows = &mut self.cx.windows;
        let st = self.cx.state.entry(id).or_insert_with(|| {
            let k = *windows as f32;
            *windows += 1;
            Stored {
                pos: at.unwrap_or((20.0 + 30.0 * k, 20.0 + 30.0 * k)),
                ..Stored::default()
            }
        });
        if let Some(at) = input.press {
            st.grab = Some((at, st.pos));
        }
        if let (Some((from, pos)), Some(at)) = (st.grab, input.drag) {
            st.pos = (pos.0 + at.0 - from.0, pos.1 + at.1 - from.1);
        }
        if input.released {
            st.grab = None;
        }
        let pos = st.pos;
        self.doc.set_translate(node, Some(pos));
        self.inside(s, build)
    }

    /// A section with a header that opens and closes it: `build` runs while it's open. Returns what `build` did,
    /// if it ran.
    #[track_caller]
    pub fn collapsing<R>(&mut self, label: &str, build: impl FnOnce(&mut Self) -> R) -> Option<R> {
        self.fold(Kind::Collapse, label, build)
    }

    /// A node of a tree: a [`Ui::collapsing`] section drawn as a line, its children indented under it.
    #[track_caller]
    pub fn tree_node<R>(&mut self, label: &str, build: impl FnOnce(&mut Self) -> R) -> Option<R> {
        self.fold(Kind::Tree, label, build)
    }

    #[track_caller]
    pub(crate) fn fold<R>(&mut self, kind: Kind, label: &str, build: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let first = std::mem::take(&mut self.cx.pending_open);
        let s = self.widget(kind, Some(label));
        self.set_label(s, shown_part(label));
        let slot = self.slot(s);
        let (id, clicks) = (slot.id, slot.input.clicks);
        let st = self.cx.state.entry(id).or_insert(Stored {
            open: first,
            ..Stored::default()
        });
        if clicks % 2 == 1 {
            st.open = !st.open;
        }
        let open = st.open;
        self.show_flag(s, "open", open);
        self.inside(s, |ui| open.then(|| build(ui)))
    }

    /// A line plot of `values`, scaled to fit.
    #[track_caller]
    pub fn plot_lines(&mut self, label: &str, values: &[f32]) -> Response {
        let s = self.widget(Kind::Plot, Some(label));
        self.set_label(s, shown_part(label));
        let (lo, hi) = values.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
            (lo.min(v), hi.max(v))
        });
        let range = if hi > lo { hi - lo } else { 1.0 };
        let mut buf = std::mem::take(&mut self.cx.scratch);
        buf.clear();
        let step = if values.len() > 1 {
            100.0 / (values.len() - 1) as f32
        } else {
            0.0
        };
        for (i, &v) in values.iter().enumerate() {
            let y = 31.0 - (v - lo) / range * 30.0;
            _ = write!(buf, "{:.1},{:.1} ", i as f32 * step, y);
        }
        let hash = hash_str(&buf);
        if self.slot(s).shown_hash != hash {
            self.cx.slots[s as usize].shown_hash = hash;
            if let Some(line) = self.slot(s).fill {
                self.doc.set_attr(line, "points", Some(buf.trim_end()));
            }
        }
        self.cx.scratch = buf;
        self.response(s, false, false)
    }

    /// Markup of the page's own, in a `div`: parsed again only when it changes.
    #[track_caller]
    pub fn html(&mut self, markup: &str) -> Response {
        let s = self.widget(Kind::Html, None);
        let hash = hash_str(markup);
        if self.slot(s).shown_hash != hash {
            self.cx.slots[s as usize].shown_hash = hash;
            let node = self.slot(s).node;
            let kids: Vec<NodeId> = self.doc.tree().children(node).collect();
            for k in kids {
                _ = self.doc.remove(k);
            }
            _ = self.doc.insert_html(node, None, markup);
        }
        self.response(s, false, false)
    }
}
