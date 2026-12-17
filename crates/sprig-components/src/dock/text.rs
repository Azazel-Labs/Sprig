//! A [`DockLayout`] as a line of text, to save and read back.

use std::fmt;
use std::str::FromStr;

use super::{Back, Collapsed, Dock, DockLayout, DropZone, FLOAT_MIN, Floating, Side};

/// The layout as a line of text: a stack is its panels in brackets, the shown one marked with `*`
/// (`[Log|*Stats]`); a split is `h` (side by side) or `v`, the first part's fraction, and its two parts
/// (`h0.25([Hierarchy],[Scene])`). A floating window follows the dock after a `;`: `f`, its place and size, and
/// what's in it (`;f40,30,320,240[Log]`). A stack in a group starts with `#` and the group's name
/// (`#tools[Hierarchy]`). A stack hidden to a side follows after a `;`: `c`, the side (`l`, `r`, `t` or `b`) and
/// its flyout's size, then where it's pinned back (the zone, `c` `l` `r` `t` or `b`, and its share), the stack, and
/// the panels it was beside as a stack (`;cl240,l0.25[Hierarchy][Scene|Log]`). In names, `\` escapes `[`, `]`,
/// `|`, `*`, `#` and itself.
impl fmt::Display for DockLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn write(d: &Dock, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match d {
                Dock::Stack { panels, current, group } => {
                    if let Some(g) = group {
                        f.write_str("#")?;
                        name(g, f)?;
                    }
                    f.write_str("[")?;
                    for (i, p) in panels.iter().enumerate() {
                        if i > 0 {
                            f.write_str("|")?;
                        }
                        if i == *current && i > 0 {
                            f.write_str("*")?;
                        }
                        name(p, f)?;
                    }
                    f.write_str("]")
                }
                Dock::Split {
                    vertical,
                    fraction,
                    first,
                    second,
                } => {
                    write!(f, "{}{}(", if *vertical { 'v' } else { 'h' }, fraction)?;
                    write(first, f)?;
                    f.write_str(",")?;
                    write(second, f)?;
                    f.write_str(")")
                }
            }
        }
        fn name(n: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            for c in n.chars() {
                if matches!(c, '[' | ']' | '|' | '*' | '#' | '\\') {
                    f.write_str("\\")?;
                }
                write!(f, "{c}")?;
            }
            Ok(())
        }
        write(&self.root, f)?;
        for w in &self.floating {
            write!(f, ";f{},{},{},{}", w.x, w.y, w.w, w.h)?;
            write(&w.dock, f)?;
        }
        for c in &self.collapsed {
            let side = match c.side {
                Side::Left => 'l',
                Side::Right => 'r',
                Side::Top => 't',
                Side::Bottom => 'b',
            };
            write!(f, ";c{side}{},{}{}", c.size, zone_char(c.back.zone), c.back.share)?;
            write(&c.dock, f)?;
            write(&Dock::stack(c.back.beside.iter().map(String::as_str)), f)?;
        }
        Ok(())
    }
}

/// Why a saved layout couldn't be read: what was wrong, and the byte it was found at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockParseError {
    pub at: usize,
    pub what: &'static str,
}

impl fmt::Display for DockParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.what, self.at)
    }
}

impl std::error::Error for DockParseError {}

impl FromStr for DockLayout {
    type Err = DockParseError;

    /// Reads a layout written by [`DockLayout`]'s `Display`. A panel named twice is an error.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut p = Parser { s: s.trim(), at: 0 };
        let root = p.dock(0)?;
        let (mut floating, mut collapsed) = (Vec::new(), Vec::new());
        while p.peek() == Some(';') {
            p.at += 1;
            if p.peek() == Some('c') {
                p.at += 1;
                collapsed.push(p.collapsed()?);
                continue;
            }
            if !collapsed.is_empty() || p.peek() != Some('f') {
                return Err(p.error("expected `f` (a floating window)"));
            }
            p.at += 1;
            let x = p.number()?;
            p.eat(',')?;
            let y = p.number()?;
            p.eat(',')?;
            let w = p.number()?;
            p.eat(',')?;
            let h = p.number()?;
            let dock = p.dock(0)?;
            if dock.is_empty() {
                return Err(p.error("a floating window needs a panel"));
            }
            floating.push(Floating {
                x,
                y,
                w: w.max(FLOAT_MIN.0),
                h: h.max(FLOAT_MIN.1),
                dock,
            });
        }
        if p.at < p.s.len() {
            return Err(p.error("more after the layout"));
        }
        let layout = DockLayout::from_parts(root, floating, collapsed);
        let names = layout.panels();
        if names.iter().enumerate().any(|(i, n)| names[..i].contains(n)) {
            return Err(DockParseError {
                at: 0,
                what: "a panel is docked twice",
            });
        }
        Ok(layout)
    }
}

struct Parser<'a> {
    s: &'a str,
    at: usize,
}

/// How deep splits may nest in a saved layout.
const MAX_DEPTH: usize = 64;

impl Parser<'_> {
    fn error(&self, what: &'static str) -> DockParseError {
        DockParseError { at: self.at, what }
    }

    fn peek(&self) -> Option<char> {
        self.s[self.at..].chars().next()
    }

    fn eat(&mut self, c: char) -> Result<(), DockParseError> {
        if self.peek() == Some(c) {
            self.at += c.len_utf8();
            Ok(())
        } else {
            Err(self.error(match c {
                '(' => "expected `(`",
                ')' => "expected `)`",
                ',' => "expected `,`",
                _ => "expected `]`",
            }))
        }
    }

    /// A floating window's place or size: a finite number, maybe negative.
    fn number(&mut self) -> Result<f32, DockParseError> {
        let len = self.s[self.at..]
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
            .unwrap_or(self.s.len() - self.at);
        let n: f32 = self.s[self.at..self.at + len]
            .parse()
            .map_err(|_| self.error("expected a number"))?;
        if !n.is_finite() {
            return Err(self.error("expected a number"));
        }
        self.at += len;
        Ok(n)
    }

    fn dock(&mut self, depth: usize) -> Result<Dock, DockParseError> {
        if depth > MAX_DEPTH {
            return Err(self.error("splits nested too deep"));
        }
        match self.peek() {
            Some('[' | '#') => self.stack(),
            Some(c @ ('h' | 'v')) => {
                self.at += 1;
                let len = self.s[self.at..]
                    .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                    .unwrap_or(self.s.len() - self.at);
                let fraction: f32 = self.s[self.at..self.at + len]
                    .parse()
                    .map_err(|_| self.error("expected a split's fraction"))?;
                if !(0.0..=1.0).contains(&fraction) {
                    return Err(self.error("a split's fraction is from 0 to 1"));
                }
                self.at += len;
                self.eat('(')?;
                let first = self.dock(depth + 1)?;
                self.eat(',')?;
                let second = self.dock(depth + 1)?;
                self.eat(')')?;
                Ok(Dock::split(c == 'v', fraction, first, second))
            }
            _ => Err(self.error("expected `[` (a stack), `h` or `v` (a split)")),
        }
    }

    /// A hidden stack, after its `;c`.
    fn collapsed(&mut self) -> Result<Collapsed, DockParseError> {
        let side = match self.peek() {
            Some('l') => Side::Left,
            Some('r') => Side::Right,
            Some('t') => Side::Top,
            Some('b') => Side::Bottom,
            _ => return Err(self.error("expected a side (`l`, `r`, `t` or `b`)")),
        };
        self.at += 1;
        let size = self.number()?;
        self.eat(',')?;
        let zone = match self.peek() {
            Some('c') => DropZone::Center,
            Some('l') => DropZone::Left,
            Some('r') => DropZone::Right,
            Some('t') => DropZone::Top,
            Some('b') => DropZone::Bottom,
            _ => return Err(self.error("expected a zone (`c`, `l`, `r`, `t` or `b`)")),
        };
        self.at += 1;
        let share = self.number()?;
        if !(0.0..=1.0).contains(&share) {
            return Err(self.error("a split's fraction is from 0 to 1"));
        }
        let dock = self.stack()?;
        if dock.is_empty() {
            return Err(self.error("a hidden stack needs a panel"));
        }
        let Dock::Stack { panels: beside, .. } = self.stack()? else {
            unreachable!()
        };
        Ok(Collapsed {
            side,
            size: size.max(1.0),
            dock,
            back: Back { zone, share, beside },
        })
    }

    /// A name, up to (not taking) the first of `stop` that isn't escaped.
    fn name(&mut self, stop: &[char]) -> Result<String, DockParseError> {
        let mut name = String::new();
        loop {
            match self.peek() {
                None => return Err(self.error("expected `]`")),
                Some('\\') => {
                    self.at += 1;
                    let c = self
                        .peek()
                        .ok_or_else(|| self.error("expected a character after `\\`"))?;
                    name.push(c);
                    self.at += c.len_utf8();
                }
                Some(c) if stop.contains(&c) => return Ok(name),
                Some(c) => {
                    name.push(c);
                    self.at += c.len_utf8();
                }
            }
        }
    }

    fn stack(&mut self) -> Result<Dock, DockParseError> {
        let group = if self.peek() == Some('#') {
            self.at += 1;
            let g = self.name(&['['])?;
            if g.is_empty() {
                return Err(self.error("a group needs a name"));
            }
            Some(g)
        } else {
            None
        };
        self.eat('[')?;
        let (mut panels, mut current) = (Vec::new(), 0);
        if self.peek() == Some(']') {
            self.at += 1;
            return Ok(Dock::Stack { panels, current, group });
        }
        loop {
            if self.peek() == Some('*') {
                self.at += 1;
                current = panels.len();
            }
            let name = self.name(&['|', ']'])?;
            if name.is_empty() {
                return Err(self.error("a panel needs a name"));
            }
            panels.push(name);
            if self.peek() == Some('|') {
                self.at += 1;
            } else {
                self.eat(']')?;
                return Ok(Dock::Stack { panels, current, group });
            }
        }
    }
}

/// A zone's letter in the text.
fn zone_char(zone: DropZone) -> char {
    match zone {
        DropZone::Center => 'c',
        DropZone::Left => 'l',
        DropZone::Right => 'r',
        DropZone::Top => 't',
        DropZone::Bottom => 'b',
    }
}
