//! Color pickers: a chip and a hex code, opening a square of saturation and value, strips of hue and opacity, the
//! channels as numbers and the hex code to type.

use std::cell::Cell;
use std::rc::Rc;

use sprig_bind::Var;
use sprig_components::{
    self as c, DragSpec, along, hsv_kept, hsv_of, parse_hex, rgb_of, write_alpha_fill, write_chip, write_hex,
    write_square_style, write_square_thumb, write_strip_thumb,
};
use sprig_document::{Document, EventKind, NodeId, User};

use crate::basic::{drawn_rect, set_label};
use crate::{Reply, Ui};

/// How the channels' number fields scrub and show: 0 to 1, a 500th a pixel.
fn channels() -> DragSpec {
    DragSpec::default().range(0.0, 1.0).speed(0.002).decimals(3)
}

/// A color of 3 or 4 channels with its opacity, 1 where it has none.
fn rgba_of<const N: usize>(a: &[f32; N]) -> [f32; 4] {
    let mut c = [0.0, 0.0, 0.0, 1.0];
    let n = N.min(4);
    c[..n].copy_from_slice(&a[..n]);
    c
}

/// `rgba` as a color of 3 or 4 channels.
fn of_rgba<const N: usize>(rgba: [f32; 4]) -> [f32; N] {
    let mut a = [0.0; N];
    let n = N.min(4);
    a[..n].copy_from_slice(&rgba[..n]);
    a
}

/// Hue, saturation and value of a color of 3 or 4 channels.
fn hsv_of_rgba(c: [f32; 4]) -> [f32; 3] {
    hsv_of([c[0], c[1], c[2]])
}

impl Ui {
    /// A color with its opacity, `[red, green, blue, alpha]` each 0 to 1 (sRGB, as CSS colors): a chip of it and
    /// its hex code, which a click opens a picker under. In the picker, a square sets saturation and value, a
    /// strip the hue and one the opacity; the channels are number fields, and the hex code is typed in a field.
    /// A press outside or Escape closes it.
    pub fn color(&mut self, doc: &mut Document, parent: NodeId, label: &str, value: &Var<[f32; 4]>) -> NodeId {
        self.color_inner(doc, parent, label, value)
    }

    /// [`Ui::color`] for a color with no opacity, `[red, green, blue]`.
    pub fn color3(&mut self, doc: &mut Document, parent: NodeId, label: &str, value: &Var<[f32; 3]>) -> NodeId {
        self.color_inner(doc, parent, label, value)
    }

    fn color_inner<const N: usize>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<[f32; N]>,
    ) -> NodeId {
        let alpha = N == 4;
        let v = value.clone();
        let mut hex = String::new();
        let (made, _) = self.popup_inner(doc, parent, &c::COLOR, label, move || {
            hex.clear();
            write_hex(v.with(rgba_of), alpha, &mut hex);
            hex.clone()
        });
        let popup = made.body.expect("a color has a picker");
        doc.set_class(made.node, "no-alpha", !alpha);
        if let Some(chip) = made.fill {
            let (v, mut buf) = (value.clone(), String::new());
            self.effect(doc, move |doc| {
                buf.clear();
                write_chip(v.with(rgba_of), &mut buf);
                doc.set_attr(chip, "style", Some(&buf));
            });
        }
        // Hue, saturation and value, kept where the color alone loses them (the hue of a gray), and kept in step
        // with a color set from outside.
        let hsv = self.var(hsv_of_rgba(value.with(rgba_of)));
        let (v, h) = (value.clone(), hsv.clone());
        self.effect(doc, move |_| {
            let c = v.with(rgba_of);
            h.set(hsv_kept([c[0], c[1], c[2]], h.peek()));
        });

        // The square: saturation across, value up.
        let square = self.component(doc, popup, &c::COLOR_SQUARE);
        let (sq, thumb) = (square.node, square.rail);
        let (h, mut buf) = (hsv.clone(), String::new());
        self.effect(doc, move |doc| {
            let [hue, s, v] = h.get();
            buf.clear();
            write_square_style(hue, &mut buf);
            doc.set_attr(sq, "style", Some(&buf));
            if let Some(t) = thumb {
                buf.clear();
                write_square_thumb(s, v, &mut buf);
                doc.set_attr(t, "style", Some(&buf));
            }
        });
        let (h, v) = (hsv.clone(), value.clone());
        self.drag_along(sq, move |doc, x, y| {
            let Some(r) = drawn_rect(doc, sq) else { return };
            let (Some(s), Some(b)) = (along(x, r.x, r.w), along(y, r.y, r.h)) else {
                return;
            };
            let [hue, ..] = h.peek();
            set_hsv(&h, &v, [hue, s, 1.0 - b]);
        });

        // The hue's strip.
        let strip = self.component(doc, popup, &c::COLOR_STRIP);
        let (node, thumb) = (strip.node, strip.rail);
        if let Some(t) = thumb {
            let (h, mut buf) = (hsv.clone(), String::new());
            self.effect(doc, move |doc| {
                buf.clear();
                write_strip_thumb(h.get()[0], &mut buf);
                doc.set_attr(t, "style", Some(&buf));
            });
        }
        let (h, v) = (hsv.clone(), value.clone());
        self.drag_along(node, move |doc, x, _| {
            let Some(hue) = drawn_rect(doc, node).and_then(|r| along(x, r.x, r.w)) else {
                return;
            };
            let [_, s, b] = h.peek();
            set_hsv(&h, &v, [hue, s, b]);
        });

        // The opacity's strip.
        if alpha {
            let strip = self.component(doc, popup, &c::COLOR_STRIP);
            let (node, thumb, fill) = (strip.node, strip.rail, strip.fill);
            doc.set_class(node, "alpha", true);
            let (v, mut buf) = (value.clone(), String::new());
            self.effect(doc, move |doc| {
                let c = v.with(rgba_of);
                if let Some(t) = thumb {
                    buf.clear();
                    write_strip_thumb(c[3], &mut buf);
                    doc.set_attr(t, "style", Some(&buf));
                }
                if let Some(f) = fill {
                    buf.clear();
                    write_alpha_fill(c, &mut buf);
                    doc.set_attr(f, "style", Some(&buf));
                }
            });
            let v = value.clone();
            self.drag_along(node, move |doc, x, _| {
                let Some(a) = drawn_rect(doc, node).and_then(|r| along(x, r.x, r.w)) else {
                    return;
                };
                let mut c = v.with(rgba_of);
                c[3] = a;
                v.set(of_rgba(c));
            });
        }

        // The channels, and the hex code.
        self.vector(doc, popup, "", value, channels());
        self.hex_field(doc, popup, value, alpha);
        made.node
    }

    /// Runs `to` with where a press on `node` went down, and where it's dragged to, until it's let go.
    fn drag_along(&mut self, node: NodeId, mut to: impl FnMut(&mut Document, f32, f32) + 'static) {
        let held = Cell::new(false);
        self.on(node, move |doc, e| match e.kind {
            EventKind::Press { x, y } => {
                held.set(true);
                to(doc, x, y);
                Reply::Handled
            }
            EventKind::Drag { x, y } if held.get() => {
                to(doc, x, y);
                Reply::Handled
            }
            EventKind::Release => {
                held.set(false);
                Reply::Unhandled
            }
            _ => Reply::Unhandled,
        });
    }

    /// A color picker's hex code field: it shows the color while it isn't being typed in, and a whole hex code
    /// typed in sets it.
    fn hex_field<const N: usize>(&mut self, doc: &mut Document, parent: NodeId, value: &Var<[f32; N]>, alpha: bool) {
        let made = self.component(doc, parent, &c::FIELD);
        set_label(doc, &made, "Hex");
        let field = made.body.expect("a field has a text field");
        // Who's typing in it, while someone is.
        let typing: Rc<Cell<Option<User>>> = Rc::new(Cell::new(None));
        let (v, t, mut buf) = (value.clone(), typing.clone(), String::new());
        self.effect(doc, move |doc| {
            buf.clear();
            write_hex(v.with(rgba_of), alpha, &mut buf);
            if t.get().is_none() && doc.value(field) != Some(buf.as_str()) {
                doc.set_value(field, &buf);
            }
        });
        let (v, t) = (value.clone(), typing.clone());
        self.on(field, move |doc, e| {
            if e.kind != EventKind::Edited {
                return Reply::Unhandled;
            }
            t.set(Some(e.user));
            if let Some(mut c) = doc.value(field).and_then(parse_hex) {
                if !alpha {
                    c[3] = 1.0;
                }
                v.set(of_rgba(c));
            }
            Reply::Handled
        });
        // Left, it shows the color again.
        let v = value.clone();
        let mut buf = String::new();
        self.tick(move |doc| {
            let Some(user) = typing.get() else { return };
            if doc.focused(user) == Some(field) {
                return;
            }
            typing.set(None);
            buf.clear();
            write_hex(v.with(rgba_of), alpha, &mut buf);
            doc.set_value(field, &buf);
        });
    }
}

/// Sets a color picker's hue, saturation and value, and its color to match, keeping its opacity.
fn set_hsv<const N: usize>(hsv: &Var<[f32; 3]>, value: &Var<[f32; N]>, to: [f32; 3]) {
    hsv.set(to);
    let [r, g, b] = rgb_of(to);
    let a = value.with(rgba_of)[3];
    value.set(of_rgba([r, g, b, a]));
}
