//! What the controls do with input, shared by every front end: how far a drag field scrubs, how it writes and
//! reads its number, where the arrow keys go in a tree view, how a picker's search matches, how far a split's bar
//! goes, and when a tooltip shows.

use std::fmt::Write as _;

use sprig_document::Key;

/// How far a press moves, in pixels, before it's a drag (scrubbing a drag field, say) rather than a click.
pub const DRAG_THRESHOLD: f32 = 3.0;

/// How a drag field turns the pointer's movement into its value, and the range and precision it keeps the value
/// in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragSpec {
    /// How much the value changes for each pixel the pointer moves. Shift moves it ten times as fast, and Alt a
    /// tenth as fast.
    pub speed: f64,
    pub min: f64,
    pub max: f64,
    /// The digits shown after the point, and kept: a scrubbed or typed value is rounded to them. 0 for an
    /// integer's field.
    pub decimals: u8,
}

impl Default for DragSpec {
    fn default() -> DragSpec {
        DragSpec {
            speed: 0.01,
            min: f64::NEG_INFINITY,
            max: f64::INFINITY,
            decimals: 3,
        }
    }
}

impl DragSpec {
    /// An integer's field: a step a pixel, no digits after the point.
    pub fn int() -> DragSpec {
        DragSpec {
            speed: 0.2,
            decimals: 0,
            ..DragSpec::default()
        }
    }

    /// This spec, with the value kept in `min..=max`.
    pub fn range(self, min: f64, max: f64) -> DragSpec {
        DragSpec { min, max, ..self }
    }

    /// This spec, changing the value by `speed` a pixel.
    pub fn speed(self, speed: f64) -> DragSpec {
        DragSpec { speed, ..self }
    }

    /// This spec, showing and keeping `decimals` digits after the point.
    pub fn decimals(self, decimals: u8) -> DragSpec {
        DragSpec { decimals, ..self }
    }

    /// The value, `dx` pixels along from where a drag started at `from`: faster with `coarse` (Shift), slower
    /// with `fine` (Alt), rounded and kept in range.
    pub fn scrub(&self, from: f64, dx: f32, coarse: bool, fine: bool) -> f64 {
        let mut speed = self.speed;
        if coarse {
            speed *= 10.0;
        }
        if fine {
            speed *= 0.1;
        }
        self.keep(from + f64::from(dx) * speed)
    }

    /// `value` rounded to the spec's digits and kept in range.
    pub fn keep(&self, value: f64) -> f64 {
        let scale = 10f64.powi(i32::from(self.decimals));
        let rounded = (value * scale).round() / scale;
        let v = if rounded.is_finite() { rounded } else { value };
        v.clamp(self.min, self.max)
    }

    /// Writes `value` as the field shows it into `out`.
    pub fn write(&self, value: f64, out: &mut String) {
        let v = if value == 0.0 { 0.0 } else { value };
        _ = write!(out, "{v:.*}", usize::from(self.decimals));
    }

    /// The value typed as `text`, rounded and kept in range: a number, with spaces around it allowed. `None` if it
    /// isn't one.
    pub fn parse(&self, text: &str) -> Option<f64> {
        let v: f64 = text.trim().parse().ok()?;
        v.is_finite().then(|| self.keep(v))
    }
}

/// Past this many choices, a picker's popup starts with a search box.
pub const SEARCH_FROM: usize = 9;

/// How many frames the pointer rests on a widget before its tooltip shows.
pub const TOOLTIP_FRAMES: u32 = 30;

/// How many frames the pointer rests on a hidden panel's side tab before its flyout slides out.
pub const FLYOUT_HOVER_FRAMES: u32 = 18;

/// How many frames the pointer is away from an open flyout (and its tab) before it slides back, unless the focus
/// is in it.
pub const FLYOUT_LEAVE_FRAMES: u32 = 36;

/// How many frames a flyout takes to slide back, after which it's hidden (`shut`).
pub const FLYOUT_SLIDE_FRAMES: u32 = 12;

/// How small, in pixels, a split pane can be dragged.
pub const MIN_PANE: f32 = 40.0;

/// Whether `text` has `part` in it, ignoring case: what a picker's search box keeps.
pub fn contains_folded(text: &str, part: &str) -> bool {
    let (text, part) = (text.as_bytes(), part.as_bytes());
    part.is_empty() || (part.len() <= text.len() && text.windows(part.len()).any(|w| w.eq_ignore_ascii_case(part)))
}

/// The share of a split's first pane with its bar dragged `at` of the way along it (0 to 1, as
/// `Document::fraction_in` has a press or a drag on the split), for a split `len` long as it's laid out
/// (`Document::element_rect`'s width, or height for one over the other): each pane keeps [`MIN_PANE`]. `None`
/// when the split is too small to share.
pub fn split_fraction(at: f32, len: f32) -> Option<f32> {
    (len > 2.0 * MIN_PANE).then(|| at.clamp(MIN_PANE / len, 1.0 - MIN_PANE / len))
}

/// The `flex-basis` percent a split's first pane is given for `fraction`, to a tenth.
pub fn split_percent(fraction: f32) -> f32 {
    (fraction.clamp(0.0, 1.0) * 1000.0).round() / 10.0
}

/// How much a log line says: its color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Level {
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl Level {
    /// Every level, least first.
    pub const ALL: [Level; 4] = [Level::Debug, Level::Info, Level::Warn, Level::Error];

    /// Its class on a log line.
    pub fn class(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

/// A row of a tree view, as the keys see it: rows inside a closed one aren't listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeRow {
    /// How deep it is: 0 for a top row.
    pub depth: u16,
    pub open: bool,
    /// It has no children.
    pub leaf: bool,
}

/// What a key does in a tree view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeMove {
    /// The focus moves to this row.
    Focus(usize),
    /// This row opens.
    Open(usize),
    /// This row closes.
    Close(usize),
    /// Nothing.
    Stay,
}

/// Where `key` goes in a tree view of `rows` from row `at`: Up and Down to the row before and after, Home and End
/// to the first and last; Right opens a closed row and goes into an open one, and Left closes an open row and goes
/// out of any other to its parent.
pub fn tree_key(rows: &[TreeRow], at: usize, key: Key) -> TreeMove {
    let Some(&row) = rows.get(at) else {
        return TreeMove::Stay;
    };
    match key {
        Key::Up if at > 0 => TreeMove::Focus(at - 1),
        Key::Down if at + 1 < rows.len() => TreeMove::Focus(at + 1),
        Key::Home if at > 0 => TreeMove::Focus(0),
        Key::End if at + 1 < rows.len() => TreeMove::Focus(rows.len() - 1),
        Key::Right if !row.leaf && !row.open => TreeMove::Open(at),
        Key::Right if row.open && rows.get(at + 1).is_some_and(|r| r.depth > row.depth) => TreeMove::Focus(at + 1),
        Key::Left if row.open && !row.leaf => TreeMove::Close(at),
        Key::Left if row.depth > 0 => rows[..at]
            .iter()
            .rposition(|r| r.depth < row.depth)
            .map_or(TreeMove::Stay, TreeMove::Focus),
        _ => TreeMove::Stay,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubbing_rounds_and_clamps() {
        let spec = DragSpec::default().range(0.0, 1.0).speed(0.01).decimals(2);
        assert_eq!(spec.scrub(0.5, 10.0, false, false), 0.6);
        assert_eq!(spec.scrub(0.5, 10.0, true, false), 1.0);
        assert_eq!(spec.scrub(0.5, 10.0, false, true), 0.51);
        assert_eq!(spec.scrub(0.5, -100.0, false, false), 0.0);
        let int = DragSpec::int();
        assert_eq!(int.scrub(3.0, 12.0, false, false), 5.0);
    }

    #[test]
    fn writing_and_reading_numbers() {
        let spec = DragSpec::default().decimals(2);
        let mut s = String::new();
        spec.write(1.0 / 3.0, &mut s);
        assert_eq!(s, "0.33");
        s.clear();
        spec.write(-0.0, &mut s);
        assert_eq!(s, "0.00");
        assert_eq!(spec.parse(" 2.456 "), Some(2.46));
        assert_eq!(spec.range(0.0, 1.0).parse("7"), Some(1.0));
        assert_eq!(spec.parse("seven"), None);
        assert_eq!(spec.parse("inf"), None);
    }

    #[test]
    fn searching_and_sharing() {
        assert!(contains_folded("Main Camera", "cam"));
        assert!(!contains_folded("Sun", "moon"));
        assert!(contains_folded("x", ""));
        assert_eq!(split_fraction(0.25, 200.0), Some(0.25));
        assert_eq!(split_fraction(0.0, 200.0), Some(0.2), "a pane keeps 40 px");
        assert_eq!(split_fraction(0.5, 60.0), None);
        assert_eq!(split_percent(0.33333), 33.3);
    }

    #[test]
    fn keys_in_a_tree() {
        let row = |depth, open, leaf| TreeRow { depth, open, leaf };
        // a (open) / b (closed) / c (leaf) / d (leaf, top)
        let rows = [
            row(0, true, false),
            row(1, false, false),
            row(1, false, true),
            row(0, false, true),
        ];
        assert_eq!(tree_key(&rows, 0, Key::Down), TreeMove::Focus(1));
        assert_eq!(tree_key(&rows, 0, Key::Up), TreeMove::Stay);
        assert_eq!(tree_key(&rows, 1, Key::End), TreeMove::Focus(3));
        assert_eq!(tree_key(&rows, 3, Key::Home), TreeMove::Focus(0));
        assert_eq!(tree_key(&rows, 1, Key::Right), TreeMove::Open(1));
        assert_eq!(tree_key(&rows, 0, Key::Right), TreeMove::Focus(1));
        assert_eq!(tree_key(&rows, 0, Key::Left), TreeMove::Close(0));
        assert_eq!(tree_key(&rows, 2, Key::Left), TreeMove::Focus(0));
        assert_eq!(tree_key(&rows, 3, Key::Left), TreeMove::Stay);
        assert_eq!(tree_key(&rows, 2, Key::Right), TreeMove::Stay);
    }
}
