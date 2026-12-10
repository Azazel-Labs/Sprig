//! Color pickers: a chip and a hex code, opening a square of saturation and value, strips of hue and opacity, the
//! channels as numbers and the hex code to type.

use sprig_components::{DragSpec, along, hsv_kept, parse_hex, rgb_of, write_css, write_hex};

use crate::{Kind, Response, Ui, mix, shown_part};

/// Mixed into a color's id to make the key its hex field's text is kept under while it's typed in.
const HEX: u64 = 0xc010_4e7a;

/// How the channels' number fields scrub and show: 0 to 1, a 500th a pixel.
fn channels() -> DragSpec {
    DragSpec::default().range(0.0, 1.0).speed(0.002).decimals(3)
}

impl Ui<'_> {
    /// A color with its opacity, `[red, green, blue, alpha]` each 0 to 1 (sRGB, as CSS colors): a chip of it and
    /// its hex code, which a click opens a picker under. In the picker, a square sets saturation and value, a
    /// strip the hue and one the opacity; the channels are number fields, and the hex code is typed in a field.
    /// A press outside or Escape closes it.
    #[track_caller]
    pub fn color(&mut self, label: &str, value: &mut [f32; 4]) -> Response {
        self.color_edit(label, value, true)
    }

    /// [`Ui::color`] for a color with no opacity, `[red, green, blue]`.
    #[track_caller]
    pub fn color3(&mut self, label: &str, value: &mut [f32; 3]) -> Response {
        let mut rgba = [value[0], value[1], value[2], 1.0];
        let r = self.color_edit(label, &mut rgba, false);
        value.copy_from_slice(&rgba[..3]);
        r
    }

    #[track_caller]
    fn color_edit(&mut self, label: &str, value: &mut [f32; 4], alpha: bool) -> Response {
        let mut hex = std::mem::take(&mut self.cx.scratch);
        hex.clear();
        write_hex(*value, alpha, &mut hex);
        let (mut changed, mut held) = (false, false);
        let start = *value;
        let (s, _) = self.popup_inner(Kind::Color, label, &hex, |ui| {
            let id = ui.cx.slots[ui.cx.stack.last().expect("a container is open").slot as usize].id;
            let kept = ui.cx.state.get(&id).map_or([0.0; 3], |st| st.hsv);
            let [mut h, mut sat, mut v] = hsv_kept([value[0], value[1], value[2]], kept);
            let mut moved = false;
            // The square: saturation across, value up.
            let sq = ui.widget(Kind::ColorSquare, None);
            let slot = ui.slot(sq);
            let (sq_node, thumb, input) = (slot.node, slot.rail, slot.input);
            held |= slot.held;
            if let Some((x, y)) = input.drag.or(input.press)
                && let Some(r) = ui.doc.drawn_rect(sq_node)
                && let (Some(a), Some(b)) = (along(x, r.x, r.w), along(y, r.y, r.h))
            {
                (sat, v) = (a, 1.0 - b);
                moved = true;
            }
            // The hue strip, and the opacity's.
            let hue = ui.widget(Kind::ColorStrip, None);
            if let Some(a) = ui.strip_at(hue, &mut held) {
                h = a;
                moved = true;
            }
            let mut a = value[3];
            let opacity = alpha.then(|| {
                let o = ui.widget(Kind::ColorStrip, None);
                ui.doc.set_class(ui.slot(o).node, "alpha", true);
                o
            });
            if let Some(o) = opacity
                && let Some(t) = ui.strip_at(o, &mut held)
            {
                a = t;
                moved = true;
            }
            let mut rgba = *value;
            if moved {
                let [r, g, b] = rgb_of([h, sat, v]);
                rgba = [r, g, b, a];
            }
            // The channels, and the hex code.
            let n = if alpha { 4 } else { 3 };
            if ui.vector("", &mut rgba[..n], channels()).changed() {
                [h, sat, v] = hsv_kept([rgba[0], rgba[1], rgba[2]], [h, sat, v]);
            }
            if let Some(typed) = ui.hex_field(id, *value, alpha) {
                rgba = typed;
                if !alpha {
                    rgba[3] = 1.0;
                }
                [h, sat, v] = hsv_kept([rgba[0], rgba[1], rgba[2]], [h, sat, v]);
            }
            ui.cx.state.entry(id).or_default().hsv = [h, sat, v];
            if rgba != *value {
                *value = rgba;
                changed = true;
            }
            // What they show.
            let mut buf = std::mem::take(&mut ui.cx.scratch);
            buf.clear();
            buf.push_str("background-color: ");
            let [r, g, b] = rgb_of([h, 1.0, 1.0]);
            write_css([r, g, b, 1.0], &mut buf);
            ui.doc.set_attr(sq_node, "style", Some(&buf));
            if let Some(t) = thumb {
                buf.clear();
                _ = std::fmt::Write::write_fmt(
                    &mut buf,
                    format_args!("left: {}%; top: {}%", percent(sat), percent(1.0 - v)),
                );
                ui.doc.set_attr(t, "style", Some(&buf));
            }
            ui.set_strip(hue, h, &mut buf);
            if let Some(o) = opacity {
                ui.set_strip(o, value[3], &mut buf);
                if let Some(fill) = ui.slot(o).fill {
                    let mut c = *value;
                    buf.clear();
                    buf.push_str("background: linear-gradient(to right, ");
                    c[3] = 0.0;
                    write_css(c, &mut buf);
                    buf.push_str(", ");
                    c[3] = 1.0;
                    write_css(c, &mut buf);
                    buf.push(')');
                    ui.doc.set_attr(fill, "style", Some(&buf));
                }
            }
            ui.cx.scratch = buf;
        });
        let id = self.slot(s).id;
        if !self.cx.state.get(&id).is_some_and(|st| st.open) {
            // Closed: the hex field shows the color when it opens again.
            self.cx.filters.remove(&mix(id, HEX));
        }
        let slot = self.slot(s);
        let (node, chip, value_text) = (slot.node, slot.fill, slot.value);
        self.doc.set_class(node, "no-alpha", !alpha);
        if *value != start {
            // The button shows what it changed to this frame.
            hex.clear();
            write_hex(*value, alpha, &mut hex);
            if let Some(t) = value_text {
                self.doc.set_text(t, &hex);
            }
        }
        if let Some(chip) = chip {
            hex.clear();
            hex.push_str("background: ");
            write_css(*value, &mut hex);
            self.doc.set_attr(chip, "style", Some(&hex));
        }
        self.cx.scratch = hex;
        let mut r = self.response(s, false, changed);
        r.held |= held;
        r
    }

    /// Where a press or drag on color strip `s` is along it, if one is.
    fn strip_at(&mut self, s: u32, held: &mut bool) -> Option<f32> {
        let slot = self.slot(s);
        *held |= slot.held;
        let (x, _) = slot.input.drag.or(slot.input.press)?;
        let r = self.doc.drawn_rect(slot.node)?;
        along(x, r.x, r.w)
    }

    /// Puts color strip `s`'s thumb `t` (0 to 1) of the way along.
    fn set_strip(&mut self, s: u32, t: f32, buf: &mut String) {
        if let Some(thumb) = self.slot(s).rail {
            buf.clear();
            _ = std::fmt::Write::write_fmt(buf, format_args!("left: {}%", percent(t)));
            self.doc.set_attr(thumb, "style", Some(buf));
        }
    }

    /// The hex code's field of the color picker with id `id`, showing `value`'s while it isn't being typed in:
    /// the color typed, when it's a whole hex code.
    #[track_caller]
    fn hex_field(&mut self, id: u64, value: [f32; 4], alpha: bool) -> Option<[f32; 4]> {
        let s = self.widget(Kind::Input, Some("Hex"));
        self.set_label(s, shown_part("Hex"));
        let field = self.slot(s).body.expect("a text field");
        let edited = self.slot(s).input.edited;
        let focused = self.doc.focused(self.cx.user) == Some(field);
        let key = mix(id, HEX);
        let mut text = self.cx.filters.remove(&key).unwrap_or_default();
        let mut typed = None;
        if edited {
            text.clear();
            text.push_str(self.doc.value(field).unwrap_or(""));
            typed = parse_hex(&text).filter(|c| *c != value);
        } else if !focused {
            // Not being typed in: it shows the color, however it changed.
            text.clear();
            write_hex(value, alpha, &mut text);
        }
        if self.doc.value(field) != Some(text.as_str()) {
            self.doc.set_value(field, &text);
        }
        self.cx.filters.insert(key, text);
        typed
    }
}

/// `t` (0 to 1) as a percent, to a tenth.
fn percent(t: f32) -> f32 {
    (t.clamp(0.0, 1.0) * 1000.0).round() / 10.0
}
