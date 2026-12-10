//! What list boxes and tables do with input, shared by every front end: where the arrow keys go, what a click
//! with Ctrl or Shift selects, how a click on a heading sorts and how far a column's edge drags.

use std::cmp::Ordering;
use std::fmt::Write as _;

use sprig_document::Key;

/// Where `key` moves a list's selection from row `at` of `len`: Up and Down to the row before and after, Home and
/// End to the first and last. `None` when it doesn't move it.
pub fn list_key(key: Key, at: Option<usize>, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let last = len - 1;
    let to = match (key, at) {
        (Key::Up, Some(i)) => i.saturating_sub(1),
        (Key::Down, Some(i)) => (i + 1).min(last),
        (Key::Up | Key::Down | Key::Home, None) | (Key::Home, _) => 0,
        (Key::End, _) => last,
        _ => return None,
    };
    (Some(to) != at).then_some(to)
}

/// What a click on row `i` does to a list's selection `selected` (a flag for each row): alone it selects only
/// `i`; with `ctrl` it turns `i` over; with `shift` it selects from `anchor` (the row last clicked without
/// Shift) to `i`, and only those. Returns whether the selection changed.
pub fn select_click(selected: &mut [bool], anchor: &mut Option<usize>, i: usize, ctrl: bool, shift: bool) -> bool {
    if i >= selected.len() {
        return false;
    }
    let before_ctrl = selected[i];
    if ctrl && !shift {
        selected[i] = !before_ctrl;
        *anchor = Some(i);
        return true;
    }
    let from = if shift {
        anchor.unwrap_or(i).min(selected.len() - 1)
    } else {
        i
    };
    let (lo, hi) = (from.min(i), from.max(i));
    if !shift {
        *anchor = Some(i);
    }
    let mut changed = false;
    for (j, s) in selected.iter_mut().enumerate() {
        let want = (lo..=hi).contains(&j) || (ctrl && *s);
        changed |= *s != want;
        *s = want;
    }
    changed
}

/// The narrowest a table's column drags to, in pixels.
pub const MIN_COLUMN: f32 = 24.0;

/// A table's column: its heading, its width in pixels, and whether a click on its heading sorts by it.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub name: String,
    pub width: f32,
    pub sortable: bool,
}

impl Column {
    /// A sortable column `width` pixels wide.
    pub fn new(name: impl Into<String>, width: f32) -> Column {
        Column {
            name: name.into(),
            width,
            sortable: true,
        }
    }

    /// This column, not sorted by a click on its heading.
    pub fn unsorted(self) -> Column {
        Column {
            sortable: false,
            ..self
        }
    }
}

/// How a table's rows are sorted: by which column, and which way. A click on a sortable column's heading sorts
/// by it, rising, and a second click turns it the other way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sort {
    /// The column sorted by, or none (the rows in their own order).
    pub column: Option<usize>,
    pub descending: bool,
}

impl Sort {
    /// The sort after a click on `column`'s heading.
    pub fn clicked(self, column: usize) -> Sort {
        if self.column == Some(column) {
            Sort {
                descending: !self.descending,
                ..self
            }
        } else {
            Sort {
                column: Some(column),
                descending: false,
            }
        }
    }

    /// `ord`, the order of two rows by the sorted column, turned for a descending sort.
    pub fn order(self, ord: Ordering) -> Ordering {
        if self.descending { ord.reverse() } else { ord }
    }

    /// The class on a column's heading: `asc` or `desc` for the column sorted by, and none for the rest.
    pub fn class(self, column: usize) -> Option<&'static str> {
        (self.column == Some(column)).then_some(if self.descending { "desc" } else { "asc" })
    }
}

/// A column's width once its edge is dragged `dx` pixels from where it was when the drag began, `start` wide.
pub fn column_width(start: f32, dx: f32) -> f32 {
    (start + dx).max(MIN_COLUMN).round()
}

/// Writes the custom properties a table's cells take their widths from to `buf`: `--sp-c0` for the first
/// column and on, and `--sp-cols` for all of them together.
pub fn write_column_widths(columns: &[Column], buf: &mut String) {
    let mut total = 0.0;
    for (i, c) in columns.iter().enumerate() {
        let w = c.width.max(MIN_COLUMN).round();
        total += w;
        _ = write!(buf, "--sp-c{i}: {w}px; ");
    }
    _ = write!(buf, "--sp-cols: {total}px");
}

/// Writes the style of the cells in column `i` to `buf`: the width its custom property gives.
pub fn write_cell_style(i: usize, buf: &mut String) {
    _ = write!(buf, "width: var(--sp-c{i})");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_in_a_list() {
        assert_eq!(list_key(Key::Down, Some(0), 3), Some(1));
        assert_eq!(list_key(Key::Down, Some(2), 3), None);
        assert_eq!(list_key(Key::Up, Some(0), 3), None);
        assert_eq!(list_key(Key::Down, None, 3), Some(0));
        assert_eq!(list_key(Key::End, Some(0), 3), Some(2));
        assert_eq!(list_key(Key::Home, Some(2), 3), Some(0));
        assert_eq!(list_key(Key::Left, Some(1), 3), None);
        assert_eq!(list_key(Key::Down, None, 0), None);
    }

    #[test]
    fn clicks_select() {
        let mut s = [false; 5];
        let mut anchor = None;
        assert!(select_click(&mut s, &mut anchor, 1, false, false));
        assert_eq!(s, [false, true, false, false, false]);
        assert!(select_click(&mut s, &mut anchor, 3, false, true));
        assert_eq!(s, [false, true, true, true, false]);
        assert!(
            select_click(&mut s, &mut anchor, 0, false, true),
            "the anchor stays at 1"
        );
        assert_eq!(s, [true, true, false, false, false]);
        assert!(select_click(&mut s, &mut anchor, 4, true, false));
        assert_eq!(s, [true, true, false, false, true]);
        assert!(select_click(&mut s, &mut anchor, 4, true, false));
        assert_eq!(s, [true, true, false, false, false]);
        assert!(!select_click(&mut s, &mut anchor, 9, false, false));
        assert!(select_click(&mut s, &mut anchor, 2, false, false));
        assert!(!select_click(&mut s, &mut anchor, 2, false, false));
    }

    #[test]
    fn sorting_and_sizing_columns() {
        let s = Sort::default().clicked(1);
        assert_eq!(
            s,
            Sort {
                column: Some(1),
                descending: false
            }
        );
        assert_eq!(s.clicked(1).class(1), Some("desc"));
        assert_eq!(
            s.clicked(1).clicked(0),
            Sort {
                column: Some(0),
                descending: false
            }
        );
        assert_eq!(s.class(0), None);
        assert_eq!(s.clicked(1).order(1.cmp(&2)), Ordering::Greater);
        assert_eq!(column_width(100.0, -90.0), MIN_COLUMN);
        assert_eq!(column_width(100.0, 20.4), 120.0);
        let mut buf = String::new();
        write_column_widths(&[Column::new("a", 100.0), Column::new("b", 50.0).unsorted()], &mut buf);
        assert_eq!(buf, "--sp-c0: 100px; --sp-c1: 50px; --sp-cols: 150px");
    }
}
