//! What a color picker does with its color, shared by every front end: hue, saturation and value from red, green
//! and blue and back, the hex code it shows and reads, and the CSS color it draws with.
//!
//! A color is `[red, green, blue, alpha]`, each 0 to 1, in sRGB as CSS colors are (not linear light).

use std::fmt::Write as _;

/// Hue, saturation and value (each 0 to 1) of `rgb`.
pub fn hsv_of([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max <= 0.0 { 0.0 } else { d / max };
    [h, s, max]
}

/// Red, green and blue (each 0 to 1) of hue, saturation and value `hsv`.
pub fn rgb_of([h, s, v]: [f32; 3]) -> [f32; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let c = v * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

/// Hue, saturation and value of `rgb`, keeping `kept`'s where `rgb` has none of its own: a gray has no hue and
/// black no saturation, so dragging a picker's color to black and back keeps the hue it had. `kept` itself when
/// it's still `rgb` (to a 255th).
pub fn hsv_kept(rgb: [f32; 3], kept: [f32; 3]) -> [f32; 3] {
    let back = rgb_of(kept);
    if back.iter().zip(rgb).all(|(a, b)| (a - b).abs() < 0.5 / 255.0) {
        return kept;
    }
    let [mut h, mut s, v] = hsv_of(rgb);
    if v <= 0.0 {
        s = kept[1];
    }
    if s <= 0.0 || v <= 0.0 {
        h = kept[0];
    }
    [h, s, v]
}

/// Where `pos` is along `len` from `start`, 0 to 1: a picker's square or strip pressed or dragged. `None` while
/// it has no length.
pub fn along(pos: f32, start: f32, len: f32) -> Option<f32> {
    (len > 0.0).then(|| ((pos - start) / len).clamp(0.0, 1.0))
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Writes `rgba`'s hex code to `buf`: `#RRGGBB`, and `#RRGGBBAA` with `alpha`.
pub fn write_hex(rgba: [f32; 4], alpha: bool, buf: &mut String) {
    let n = if alpha { 4 } else { 3 };
    buf.push('#');
    for &c in &rgba[..n] {
        _ = write!(buf, "{:02X}", byte(c));
    }
}

/// The color a hex code is, `#` or not: `RGB`, `RGBA`, `RRGGBB` or `RRGGBBAA`, alpha 1 where it's left out.
pub fn parse_hex(text: &str) -> Option<[f32; 4]> {
    let t = text.trim();
    let t = t.strip_prefix('#').unwrap_or(t);
    if !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| {
        u8::from_str_radix(&t[i..=i], 16)
            .ok()
            .map(|d| f32::from(d * 17) / 255.0)
    };
    let pair = |i: usize| u8::from_str_radix(&t[i..i + 2], 16).ok().map(|d| f32::from(d) / 255.0);
    match t.len() {
        3 | 4 => Some([
            digit(0)?,
            digit(1)?,
            digit(2)?,
            if t.len() == 4 { digit(3)? } else { 1.0 },
        ]),
        6 | 8 => Some([pair(0)?, pair(2)?, pair(4)?, if t.len() == 8 { pair(6)? } else { 1.0 }]),
        _ => None,
    }
}

/// Writes `rgba` to `buf` as a CSS color: `rgba(r, g, b, a)`.
pub fn write_css(rgba: [f32; 4], buf: &mut String) {
    let [r, g, b, _] = rgba.map(byte);
    // Alpha to a 255th too, so a color written twice reads the same.
    let a = f32::from(byte(rgba[3])) / 255.0;
    _ = write!(buf, "rgba({r}, {g}, {b}, {a:.3})");
}

/// `t` (0 to 1) as a percent, to a tenth.
fn percent(t: f32) -> f32 {
    (t.clamp(0.0, 1.0) * 1000.0).round() / 10.0
}

/// Writes the style of a color picker's square ([`COLOR_SQUARE`](crate::COLOR_SQUARE)) for hue `h`: its
/// background, the hue at full saturation and value, which its gradients shade.
pub fn write_square_style(h: f32, buf: &mut String) {
    buf.push_str("background-color: ");
    let [r, g, b] = rgb_of([h, 1.0, 1.0]);
    write_css([r, g, b, 1.0], buf);
}

/// Writes the style of a color picker square's thumb for saturation `s` (across) and value `v` (up).
pub fn write_square_thumb(s: f32, v: f32, buf: &mut String) {
    _ = write!(buf, "left: {}%; top: {}%", percent(s), percent(1.0 - v));
}

/// Writes the style of a color strip's ([`COLOR_STRIP`](crate::COLOR_STRIP)) thumb, `t` (0 to 1) of the way
/// along.
pub fn write_strip_thumb(t: f32, buf: &mut String) {
    _ = write!(buf, "left: {}%", percent(t));
}

/// Writes the style of an opacity strip's fill for `rgba`: the color from clear to opaque.
pub fn write_alpha_fill(rgba: [f32; 4], buf: &mut String) {
    let [r, g, b, _] = rgba;
    buf.push_str("background: linear-gradient(to right, ");
    write_css([r, g, b, 0.0], buf);
    buf.push_str(", ");
    write_css([r, g, b, 1.0], buf);
    buf.push(')');
}

/// Writes the style of a color's chip for `rgba`: its background.
pub fn write_chip(rgba: [f32; 4], buf: &mut String) {
    buf.push_str("background: ");
    write_css(rgba, buf);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trips() {
        for rgb in [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 1.0, 0.0],
            [0.2, 0.4, 0.6],
            [0.5, 0.5, 0.5],
            [0.0, 0.0, 0.0],
        ] {
            let back = rgb_of(hsv_of(rgb));
            for (a, b) in back.iter().zip(rgb) {
                assert!((a - b).abs() < 1e-5, "{rgb:?} came back {back:?}");
            }
        }
        assert_eq!(hsv_of([0.0, 1.0, 0.0])[0], 1.0 / 3.0);
    }

    #[test]
    fn gray_and_black_keep_the_hue() {
        let kept = [0.6, 0.8, 0.9];
        assert_eq!(hsv_kept([0.0, 0.0, 0.0], kept), [0.6, 0.8, 0.0]);
        assert_eq!(hsv_kept([0.5, 0.5, 0.5], kept), [0.6, 0.0, 0.5]);
        assert_eq!(hsv_kept(rgb_of(kept), kept), kept);
        assert_eq!(hsv_kept([1.0, 0.0, 0.0], kept), [0.0, 1.0, 1.0]);
    }

    #[test]
    fn hex_codes() {
        let mut buf = String::new();
        write_hex([1.0, 0.5, 0.0, 0.25], true, &mut buf);
        assert_eq!(buf, "#FF800040");
        buf.clear();
        write_hex([1.0, 0.5, 0.0, 0.25], false, &mut buf);
        assert_eq!(buf, "#FF8000");
        assert_eq!(parse_hex("#ff8000"), Some([1.0, 128.0 / 255.0, 0.0, 1.0]));
        assert_eq!(parse_hex(" f80 "), Some([1.0, 136.0 / 255.0, 0.0, 1.0]));
        assert_eq!(parse_hex("#0000ff80").map(|c| c[3]), Some(128.0 / 255.0));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#ggg"), None);
        assert_eq!(parse_hex("#é12"), None);
        buf.clear();
        write_css([1.0, 0.0, 0.5, 1.0], &mut buf);
        assert_eq!(buf, "rgba(255, 0, 128, 1.000)");
    }
}
