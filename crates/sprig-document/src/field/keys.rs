//! What keys do in a text field: move the caret and selection, delete, copy, cut and paste, and Enter.

use super::{EnterKey, InputMode, KeyboardMode, next, prev, word_end, word_start};
use sprig_dom::NodeId;

use crate::Document;
use crate::focus::{Key, KeyOutcome, User};

impl Document {
    /// What a key of `user`'s does to the field they're editing or their on-screen keyboard, if anything.
    pub(crate) fn field_key(&mut self, user: User, key: Key, shift: bool) -> Option<KeyOutcome> {
        self.field_key_on(user, key, shift, false)
    }

    /// What a key of `user`'s real keyboard does while their on-screen keyboard is open: it acts on the field
    /// they're editing, as it would with no on-screen keyboard, and the on-screen keyboard's focus stays on its
    /// key for their gamepad. Enter submits; Escape closes the on-screen keyboard, and Tab closes it and moves
    /// on (`None`: as Tab does). Its characters come in as [`crate::Input::Text`].
    pub(crate) fn typed_key(&mut self, user: User, key: Key, shift: bool) -> Option<KeyOutcome> {
        let field = self.editing(user)?;
        match key {
            Key::Tab => {
                self.close_keyboard(user);
                None
            }
            Key::Escape => {
                self.close_keyboard(user);
                Some(KeyOutcome::Focused(field))
            }
            Key::Enter if self.is_area(field) => Some(self.type_line_break(user, field)),
            Key::Enter => Some(self.enter_in_field(user, field)),
            Key::Up | Key::Down if self.is_area(field) => self.field_key_on(user, key, shift, true),
            Key::Space | Key::Up | Key::Down => Some(KeyOutcome::Caret(field)),
            Key::PageUp | Key::PageDown => None,
            _ => self.field_key_on(user, key, shift, true),
        }
    }

    /// [`Document::field_key`], or with `typed`, [`Document::typed_key`]'s keys that act on the field as if it
    /// had the focus.
    fn field_key_on(&mut self, user: User, key: Key, shift: bool, typed: bool) -> Option<KeyOutcome> {
        let focused = self.focused(user);
        if !typed && let Some(action) = focused.and_then(|n| self.os_key(user, n)) {
            match key {
                Key::Enter | Key::Space => return Some(self.press_key(user, action)),
                _ => {}
            }
        }
        let e = self.selection(user)?;
        let field = e.field;
        if key == Key::Escape {
            return self.close_keyboard(user).then_some(KeyOutcome::Focused(field));
        }
        let area = self.field_index(field).filter(|&i| self.fields.list[i].multiline);
        let v = self.value(field)?;
        let (len, r, on_field) = (v.len(), e.range(), typed || focused == Some(field));
        let to = |caret: usize| (if shift { e.anchor } else { caret }, caret);
        let (anchor, caret) = match key {
            // A line up or down; on the first or last line, to the text's start or end, and from there the focus
            // moves on.
            Key::Up | Key::Down if on_field && area.is_some() => {
                let (i, down) = (area.expect("a text area"), key == Key::Down);
                match self.area_vertical(i, e.caret, down) {
                    Some(c) => to(c),
                    None if e.caret != if down { len } else { 0 } => to(if down { len } else { 0 }),
                    None => return None,
                }
            }
            Key::Home | Key::End if on_field && area.is_some() => {
                to(self.area_line_edge(area.expect("a text area"), e.caret, key == Key::End))
            }
            Key::Left | Key::Right if on_field => {
                let left = key == Key::Left;
                to(match (shift, r.is_empty(), left) {
                    (false, false, true) => r.start,
                    (false, false, false) => r.end,
                    (_, _, true) => prev(v, e.caret),
                    (_, _, false) => next(v, e.caret),
                })
            }
            Key::WordLeft if on_field => to(if shift || r.is_empty() {
                word_start(v, e.caret)
            } else {
                r.start
            }),
            Key::WordRight if on_field => to(if shift || r.is_empty() {
                word_end(v, e.caret)
            } else {
                r.end
            }),
            Key::Home if on_field => to(0),
            Key::End if on_field => to(len),
            Key::SelectAll => (0, len),
            Key::Backspace | Key::Delete => return Some(self.delete(user, key == Key::Backspace, field)),
            Key::BackspaceWord | Key::DeleteWord => {
                let at = if !r.is_empty() {
                    r
                } else if key == Key::BackspaceWord {
                    word_start(v, e.caret)..e.caret
                } else {
                    e.caret..word_end(v, e.caret)
                };
                return Some(if self.replace(user, at, "") {
                    KeyOutcome::Edited(field)
                } else {
                    KeyOutcome::Caret(field)
                });
            }
            Key::Copy | Key::Cut => {
                // A password isn't copied; nor is nothing.
                let i = self.field_index(field)?;
                if r.is_empty() || self.fields.list[i].password {
                    return Some(KeyOutcome::Caret(field));
                }
                let copied = &mut self.input.copied;
                copied.clear();
                copied.push_str(&self.fields.list[i].value[r.clone()]);
                self.send_copied();
                if key == Key::Copy {
                    return Some(KeyOutcome::Copied(field));
                }
                self.replace(user, r, "");
                return Some(KeyOutcome::Cut(field));
            }
            Key::Paste => return Some(self.paste_from_clipboard(user, field)),
            // On Sprig's keyboard, Enter opens it, unless the field wants none.
            Key::Enter
                if on_field
                    && self.keyboard_mode(user) == KeyboardMode::OnScreen
                    && self.input_hints_of(field).is_some_and(|h| h.mode != InputMode::None) =>
            {
                return Some(
                    self.open_keyboard(user, true)
                        .map_or(KeyOutcome::Ignored, KeyOutcome::Focused),
                );
            }
            Key::Enter if on_field && area.is_some() => return Some(self.type_line_break(user, field)),
            Key::Enter if on_field => return Some(self.enter_in_field(user, field)),
            _ => return None,
        };
        self.select(user, anchor, caret);
        Some(KeyOutcome::Caret(field))
    }

    /// Enter in one-line field `field` from `user`'s real keyboard: it moves the focus on or back when the
    /// field's `enterkeyhint` says Next or Previous, as Tab does, and otherwise submits the field.
    fn enter_in_field(&mut self, user: User, field: NodeId) -> KeyOutcome {
        match self.input_hints_of(field).map(|h| h.enter) {
            Some(EnterKey::Next) => self.move_on(user, false),
            Some(EnterKey::Previous) => self.move_on(user, true),
            _ => KeyOutcome::Submitted(field),
        }
    }
}
