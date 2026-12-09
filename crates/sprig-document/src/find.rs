//! An app's Edit menu past the clipboard: deleting what's selected, finding text in the field being edited or on
//! the page, and replacing it in a field.

use std::ops::Range;

use crate::input::FieldKind;
use crate::{Document, KeyOutcome, NodeId, User};

#[cfg(test)]
mod tests;

/// How [`Document::find`] and the replacing methods match.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    /// Finds the match before the selection, rather than after it.
    pub backwards: bool,
    /// Only text in the same case matches: without it, `Sprig` matches `sprig` and `SPRIG`.
    pub match_case: bool,
}

/// Where `needle` is in `hay`, first to last, not overlapping: none for an empty one.
pub(crate) fn occurrences<'a>(
    hay: &'a str,
    needle: &'a str,
    match_case: bool,
) -> impl Iterator<Item = Range<usize>> + 'a {
    let mut from = 0;
    std::iter::from_fn(move || {
        if needle.is_empty() {
            return None;
        }
        while from < hay.len() {
            let start = from;
            match match_at(hay, start, needle, match_case) {
                Some(end) => {
                    from = end;
                    return Some(start..end);
                }
                None => from += hay[start..].chars().next().map_or(1, char::len_utf8),
            }
        }
        None
    })
}

/// Where a match of `needle` that starts at byte `at` of `hay` ends, if one does.
fn match_at(hay: &str, at: usize, needle: &str, match_case: bool) -> Option<usize> {
    let mut chars = hay[at..].char_indices();
    let mut end = at;
    for n in needle.chars() {
        let (i, h) = chars.next()?;
        let same = h == n || (!match_case && h.to_lowercase().eq(n.to_lowercase()));
        if !same {
            return None;
        }
        end = at + i + h.len_utf8();
    }
    Some(end)
}

/// Of `found`, in order, the first that starts at `from` or after it, or going backwards the last that ends at
/// it or before; past the end (or the start), round to the first (or the last).
pub(crate) fn pick<T: Copy + Ord>(
    found: impl Iterator<Item = (T, T)>,
    from: Option<T>,
    backwards: bool,
) -> Option<(T, T)> {
    let (mut first, mut last, mut hit) = (None, None, None);
    for (start, end) in found {
        first = first.or(Some((start, end)));
        last = Some((start, end));
        if backwards {
            if from.is_none_or(|f| end <= f) {
                hit = Some((start, end));
            }
        } else if from.is_none_or(|f| start >= f) {
            return Some((start, end));
        }
    }
    hit.or(if backwards { last } else { first })
}

impl Document {
    /// Deletes what `user` has selected in the field they're editing, as Delete does with a selection: for an
    /// app's Edit menu or a context menu. [`KeyOutcome::Edited`], [`KeyOutcome::Caret`] with nothing selected, or
    /// [`KeyOutcome::Ignored`] when they aren't editing a field (text selected on the page can't be deleted).
    pub fn delete(&mut self, user: User) -> KeyOutcome {
        let Some(e) = self.selection(user) else {
            return KeyOutcome::Ignored;
        };
        let r = e.range();
        if r.is_empty() {
            return KeyOutcome::Caret(e.field);
        }
        self.end_compose(user);
        if self.replace(user, r, "") {
            KeyOutcome::Edited(e.field)
        } else {
            KeyOutcome::Caret(e.field)
        }
    }

    /// Finds `needle` after what `user` has selected (or before it, [`FindOptions::backwards`]), going round past
    /// the end, and selects it: in the field they're editing, or else in the text on the page they can select,
    /// whose scroll containers scroll to show it. Returns the field, or the element the text flows in, for a
    /// host that scrolls the page itself to show it ([`Document::element_rect`]); `None` when nothing matches.
    /// A password can't be searched.
    pub fn find(&mut self, user: User, needle: &str, options: FindOptions) -> Option<NodeId> {
        if self.editing(user).is_some() {
            return self.find_in_field(user, needle, options);
        }
        let owner = self.find_on_page(user, needle, options)?;
        self.scroll_into_view(owner);
        Some(owner)
    }

    /// Replaces what `user` has selected in the field they're editing with `with`, if it's a match of `needle`,
    /// then finds the next one, as [`Document::find`] does: for an Edit menu's Replace. [`KeyOutcome::Edited`]
    /// when it replaced one, [`KeyOutcome::Caret`] when it only selected the next, or [`KeyOutcome::Ignored`]
    /// when they aren't editing a field or nothing in it matches. Text on the page can't be replaced.
    pub fn replace_next(&mut self, user: User, needle: &str, with: &str, options: FindOptions) -> KeyOutcome {
        let Some((e, value)) = self.searchable(user) else {
            return KeyOutcome::Ignored;
        };
        let r = e.range();
        let hit =
            !r.is_empty() && occurrences(&value[r.clone()], needle, options.match_case).next() == Some(0..r.len());
        if !hit {
            return match self.find_in_field(user, needle, options) {
                Some(field) => KeyOutcome::Caret(field),
                None => KeyOutcome::Ignored,
            };
        }
        self.end_compose(user);
        let edited = self.replace(user, r.clone(), with);
        // Going backwards, from before what took its place, so it isn't found again.
        if options.backwards {
            self.select(user, r.start, r.start);
        }
        self.find_in_field(user, needle, options);
        if edited {
            KeyOutcome::Edited(e.field)
        } else {
            KeyOutcome::Caret(e.field)
        }
    }

    /// Replaces every match of `needle` in the field `user` is editing with `with`, leaving their caret at the
    /// end. Returns how many it replaced: none when they aren't editing a field.
    pub fn replace_all(&mut self, user: User, needle: &str, with: &str, options: FindOptions) -> usize {
        let Some((_, value)) = self.searchable(user) else {
            return 0;
        };
        let (mut out, mut last, mut n) = (String::with_capacity(value.len()), 0, 0);
        for m in occurrences(&value, needle, options.match_case) {
            out.push_str(&value[last..m.start]);
            out.push_str(with);
            last = m.end;
            n += 1;
        }
        if n == 0 {
            return 0;
        }
        out.push_str(&value[last..]);
        self.end_compose(user);
        self.replace(user, 0..value.len(), &out);
        n
    }

    /// `user`'s selection in the field they're editing and its value, unless it's a password.
    fn searchable(&self, user: User) -> Option<(crate::Selection, String)> {
        let e = self.selection(user)?;
        if FieldKind::of(self.attr(e.field, "type")) == FieldKind::Password {
            return None;
        }
        Some((e, self.value(e.field)?.to_owned()))
    }

    /// Selects the next match of `needle` in the field `user` is editing (see [`Document::find`]).
    fn find_in_field(&mut self, user: User, needle: &str, options: FindOptions) -> Option<NodeId> {
        let (e, value) = self.searchable(user)?;
        let r = e.range();
        let from = if options.backwards { r.start } else { r.end };
        let found = occurrences(&value, needle, options.match_case).map(|m| (m.start, m.end));
        let (start, end) = pick(found, Some(from), options.backwards)?;
        self.select(user, start, end);
        self.scroll_into_view(e.field);
        Some(e.field)
    }
}
