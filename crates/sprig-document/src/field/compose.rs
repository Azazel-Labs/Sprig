//! Input methods' compositions: text a user is composing (pinyin turning into hanzi, a dead key's accent
//! waiting for its letter, a handwriting panel's guess) shown in the field they're editing, underlined, until
//! the input method commits it as text or takes it back.

use sprig_dom::NodeId;
use sprig_layout::Rect;

use super::{KeyOutcome, User, floor, push_clean};
use crate::Document;

impl Document {
    /// Shows `text` as `user`'s composition in the field they're editing, at their caret, with the input
    /// method's selected part `cursor` (bytes of `text`; `None` puts the caret at its end). Their selection is
    /// deleted as the composition starts, as typing over it would. Empty `text` takes the composition back.
    /// What's committed comes in as text ([`Document::insert_text`]), in its place.
    ///
    /// Returns [`KeyOutcome::Edited`] when starting deleted a selection, [`KeyOutcome::Caret`] otherwise, and
    /// [`KeyOutcome::Ignored`] when the user isn't editing a field, the field is a password's (input methods
    /// stay off there), or another user is composing in it.
    pub fn compose(&mut self, user: User, text: &str, cursor: Option<(usize, usize)>) -> KeyOutcome {
        let Some(e) = self.selection(user) else {
            return KeyOutcome::Ignored;
        };
        let field = e.field;
        let Some(i) = self.field_index(field) else {
            return KeyOutcome::Ignored;
        };
        let f = &self.fields.list[i];
        if f.password || f.preedit.user.is_some_and(|u| u != user) {
            return KeyOutcome::Ignored;
        }
        let composing = f.preedit.user.is_some();
        if text.is_empty() {
            if composing {
                self.end_compose(user);
            }
            return KeyOutcome::Caret(field);
        }
        let mut edited = false;
        if !composing && !e.range().is_empty() {
            edited = self.replace(user, e.range(), "");
        }
        let caret = self.selection(user).map_or(0, |e| e.caret);
        if !composing && self.fields.list[i].marks[user.index()].is_some() {
            self.preedit_mark(i);
        }
        let f = &mut self.fields.list[i];
        let p = &mut f.preedit;
        if !composing {
            p.at = caret;
        }
        p.user = Some(user);
        p.text.clear();
        push_clean(&mut p.text, text, usize::MAX, false);
        let end = p.text.len();
        let (a, b) = cursor.unwrap_or((end, end));
        p.cursor = (floor(&p.text, a), floor(&p.text, b));
        f.follow = Some(user);
        self.refresh(i);
        if edited {
            KeyOutcome::Edited(field)
        } else {
            KeyOutcome::Caret(field)
        }
    }

    /// Makes field `i`'s `sprig-preedit` box, if it hasn't one yet.
    fn preedit_mark(&mut self, i: usize) {
        if self.fields.list[i].preedit.mark.is_some() {
            return;
        }
        let inner = self.fields.list[i].inner;
        let mark = self.new_element(inner, "sprig-preedit", &[]);
        self.restructured();
        self.fields.list[i].preedit.mark = Some(mark);
    }

    /// Takes back `user`'s composition, if they have one: the field shows its value again.
    pub(crate) fn end_compose(&mut self, user: User) {
        let Some(e) = self.fields.edits[user.index()] else {
            return;
        };
        let Some(i) = self.field_index(e.field) else { return };
        if self.fields.list[i].preedit.user != Some(user) {
            return;
        }
        self.fields.list[i].preedit.user = None;
        self.refresh(i);
    }

    /// The text `user` is composing, and its selected part, while they are.
    pub fn composition(&self, user: User) -> Option<(&str, (usize, usize))> {
        let e = self.fields.edits[user.index()]?;
        let p = &self.fields.list[self.field_index(e.field)?].preedit;
        (p.user == Some(user)).then_some((p.text.as_str(), p.cursor))
    }

    /// Where `user`'s caret was drawn in field `field` by the last update, on the page: a line as tall as the
    /// field's text box (a text area's caret's line), for a host to put an input method's candidates by.
    pub(crate) fn caret_rect(&self, user: User, field: NodeId) -> Option<Rect> {
        let f = &self.fields.list[self.field_index(field)?];
        let text = self.seen_text_rect(field, f.inner)?;
        let field_rect = self.drawn_rect(field)?;
        let x = (text.x + f.carets[user.index()]).clamp(field_rect.x, field_rect.right());
        if f.multiline {
            let (top, h) = f.rows[user.index()];
            let y = (text.y + top).clamp(field_rect.y, field_rect.bottom());
            return Some(Rect::new(x, y, 1.0, h));
        }
        Some(Rect::new(x, text.y, 1.0, text.h))
    }
}
