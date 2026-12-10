//! Reading SVG's attribute syntax: path data, number lists and transforms.

use super::{IDENTITY, Path, PathBuilder, Point, Transform, concat};

/// Reads SVG path data (`d`). Like SVG, it draws up to the first error, and reports whether there was one.
pub fn parse_path_data(d: &str) -> (Path, bool) {
    let mut p = PathBuilder::new();
    let mut r = Numbers::new(d);
    let mut cmd = 0u8;
    // The last curve's second control point, for `S` and `T` to reflect.
    let mut last_cubic: Option<Point> = None;
    let mut last_quad: Option<Point> = None;
    let mut ok = true;
    loop {
        r.skip_separators();
        let Some(&c) = r.bytes.get(r.pos) else { break };
        if c.is_ascii_alphabetic() {
            cmd = c;
            r.pos += 1;
            if matches!(c, b'Z' | b'z') {
                p.close();
                (last_cubic, last_quad) = (None, None);
                continue;
            }
        } else if cmd == 0 || matches!(cmd, b'Z' | b'z') {
            ok = false;
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let o = if rel { p.current() } else { [0.0, 0.0] };
        let pt = |r: &mut Numbers<'_>| -> Option<Point> { Some([r.number()? + o[0], r.number()? + o[1]]) };
        let done = (|| -> Option<()> {
            let (mut cubic, mut quad) = (None, None);
            match cmd.to_ascii_uppercase() {
                b'M' => {
                    p.move_to(pt(&mut r)?);
                    // Pairs after a moveto are linetos.
                    cmd = if rel { b'l' } else { b'L' };
                }
                b'L' => p.line_to(pt(&mut r)?),
                b'H' => {
                    let x = r.number()? + o[0];
                    p.line_to([x, p.current()[1]]);
                }
                b'V' => {
                    let y = r.number()? + o[1];
                    p.line_to([p.current()[0], y]);
                }
                b'C' => {
                    let (c1, c2, e) = (pt(&mut r)?, pt(&mut r)?, pt(&mut r)?);
                    p.cubic_to(c1, c2, e);
                    cubic = Some(c2);
                }
                b'S' => {
                    let cur = p.current();
                    let c1 = last_cubic.map_or(cur, |c| [2.0 * cur[0] - c[0], 2.0 * cur[1] - c[1]]);
                    let (c2, e) = (pt(&mut r)?, pt(&mut r)?);
                    p.cubic_to(c1, c2, e);
                    cubic = Some(c2);
                }
                b'Q' => {
                    let (c, e) = (pt(&mut r)?, pt(&mut r)?);
                    p.quad_to(c, e);
                    quad = Some(c);
                }
                b'T' => {
                    let cur = p.current();
                    let c = last_quad.map_or(cur, |c| [2.0 * cur[0] - c[0], 2.0 * cur[1] - c[1]]);
                    let e = pt(&mut r)?;
                    p.quad_to(c, e);
                    quad = Some(c);
                }
                b'A' => {
                    let (rx, ry, rot) = (r.number()?, r.number()?, r.number()?);
                    let (large, sweep) = (r.flag()?, r.flag()?);
                    let e = pt(&mut r)?;
                    p.arc_to(rx, ry, rot, large, sweep, e);
                }
                _ => return None,
            }
            (last_cubic, last_quad) = (cubic, quad);
            Some(())
        })();
        if done.is_none() {
            ok = false;
            break;
        }
    }
    (p.finish(), ok)
}

/// Numbers in SVG's attribute syntax: separated by whitespace or commas, or by nothing where a sign or a second
/// decimal point starts the next.
pub(crate) struct Numbers<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Numbers<'a> {
    pub fn new(s: &'a str) -> Numbers<'a> {
        Numbers {
            bytes: s.as_bytes(),
            pos: 0,
        }
    }

    pub fn skip_separators(&mut self) {
        while self
            .bytes
            .get(self.pos)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b',')
        {
            self.pos += 1;
        }
    }

    pub fn at_end(&mut self) -> bool {
        self.skip_separators();
        self.pos >= self.bytes.len()
    }

    pub fn number(&mut self) -> Option<f32> {
        self.skip_separators();
        let b = self.bytes;
        let start = self.pos;
        let mut i = start;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let digits = |i: &mut usize| {
            let s = *i;
            while b.get(*i).is_some_and(u8::is_ascii_digit) {
                *i += 1;
            }
            *i > s
        };
        let int = digits(&mut i);
        let mut frac = false;
        if b.get(i) == Some(&b'.') {
            i += 1;
            frac = digits(&mut i);
        }
        if !int && !frac {
            return None;
        }
        if matches!(b.get(i), Some(b'e' | b'E')) {
            let mut j = i + 1;
            if matches!(b.get(j), Some(b'+' | b'-')) {
                j += 1;
            }
            if digits(&mut j) {
                i = j;
            }
        }
        let v = std::str::from_utf8(&b[start..i]).ok()?.parse().ok()?;
        self.pos = i;
        Some(v)
    }

    /// An arc flag: one `0` or `1`, which needn't be separated from what follows.
    pub fn flag(&mut self) -> Option<bool> {
        self.skip_separators();
        let f = match self.bytes.get(self.pos)? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.pos += 1;
        Some(f)
    }
}

/// A list of numbers, as `points` and `viewBox` hold; `None` if anything else is in it.
pub fn parse_numbers(s: &str, out: &mut Vec<f32>) -> Option<()> {
    out.clear();
    let mut r = Numbers::new(s);
    while !r.at_end() {
        out.push(r.number()?);
    }
    Some(())
}

/// SVG's `transform` attribute: `matrix`, `translate`, `scale`, `rotate`, `skewX` and `skewY`, applied left to
/// right as written (the first is outermost).
pub fn parse_transform(s: &str) -> Option<Transform> {
    let mut t = IDENTITY;
    let mut rest = s.trim();
    let mut args = [0.0f32; 6];
    while !rest.is_empty() {
        let open = rest.find('(')?;
        let close = rest[open..].find(')')? + open;
        let name = rest[..open].trim();
        let mut r = Numbers::new(&rest[open + 1..close]);
        let mut n = 0;
        while !r.at_end() {
            if n == 6 {
                return None;
            }
            args[n] = r.number()?;
            n += 1;
        }
        let a = &args[..n];
        let m: Transform = match (name, a.len()) {
            ("matrix", 6) => [a[0], a[1], a[2], a[3], a[4], a[5]],
            ("translate", 1) => [1.0, 0.0, 0.0, 1.0, a[0], 0.0],
            ("translate", 2) => [1.0, 0.0, 0.0, 1.0, a[0], a[1]],
            ("scale", 1) => [a[0], 0.0, 0.0, a[0], 0.0, 0.0],
            ("scale", 2) => [a[0], 0.0, 0.0, a[1], 0.0, 0.0],
            ("rotate", 1 | 3) => {
                let (s, c) = a[0].to_radians().sin_cos();
                let r = [c, s, -s, c, 0.0, 0.0];
                if a.len() == 3 {
                    let (cx, cy) = (a[1], a[2]);
                    concat(
                        &concat(&[1.0, 0.0, 0.0, 1.0, cx, cy], &r),
                        &[1.0, 0.0, 0.0, 1.0, -cx, -cy],
                    )
                } else {
                    r
                }
            }
            ("skewX", 1) => [1.0, 0.0, a[0].to_radians().tan(), 1.0, 0.0, 0.0],
            ("skewY", 1) => [1.0, a[0].to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            _ => return None,
        };
        t = concat(&t, &m);
        rest = rest[close + 1..].trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }
    Some(t)
}
