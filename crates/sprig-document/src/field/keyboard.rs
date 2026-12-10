//! Sprig's own on-screen keyboards: one per user, made the first time it opens, placed by the field they're
//! editing, with keys that type into it.

use sprig_dom::{NodeId, NodeKind, Span};

use super::{Action, Keyboard, KeyboardMode, OsKey};
use crate::Document;
use crate::focus::{FocusFrom, KeyOutcome, User};

/// The letters page's rows of characters, and the symbols page's, key for key.
const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"];
const SYMBOLS: [&str; 4] = ["1234567890", "!@#$%^&*()", "-_=+;:'\"/", "<>\\|~`?"];

impl Document {
    /// Places user `u`'s open keyboard below the field they're editing, or above it when it doesn't fit below,
    /// within the page.
    pub(super) fn place_keyboard(&mut self, u: usize) -> bool {
        let Some(k) = self.fields.keyboards[u].as_ref().filter(|k| k.open) else {
            return false;
        };
        let root = k.root;
        let Some(field) = self.fields.edits[u].map(|e| e.field) else {
            return false;
        };
        // Where the field is seen: in a window moved with a translate, say, not where it's laid out.
        let Some(at) = self.drawn_rect(field) else {
            return false;
        };
        let Some((frame, _)) = self.current.as_ref() else {
            return false;
        };
        let Some(r) = frame.layout.box_of(root).map(|b| b.rect) else {
            return false;
        };
        let (page_w, page_h) = (
            frame.layout.size.0.max(frame.viewport.width),
            frame.layout.size.1.max(frame.viewport.height),
        );
        const GAP: f32 = 4.0;
        let x = at.x.min(page_w - r.w).max(0.0);
        let below = at.bottom() + GAP;
        let y = if below + r.h > page_h && at.y - GAP - r.h >= 0.0 {
            at.y - GAP - r.h
        } else {
            below
        };
        self.set_translate(root, Some((x.round(), y.round())))
    }

    /// Whether `user`'s keys can move their focus to `node`: while their on-screen keyboard is open, only to its
    /// keys; otherwise not to any keyboard's.
    pub(crate) fn reachable(&self, user: User, node: NodeId) -> bool {
        match &self.fields.keyboards[user.index()] {
            Some(k) if k.open => k.has(node),
            _ => !self.fields.keyboards.iter().flatten().any(|k| k.has(node)),
        }
    }

    /// Whether `user` may focus `node` at all: not another user's on-screen key.
    pub(crate) fn may_focus(&self, user: User, node: NodeId) -> bool {
        !self
            .fields
            .keyboards
            .iter()
            .enumerate()
            .any(|(u, k)| u != user.index() && k.as_ref().is_some_and(|k| k.has(node)))
    }

    /// Chooses how `user` types into text fields: on the host's keyboard, or on Sprig's on-screen one. Leaving
    /// the on-screen keyboard closes it.
    pub fn set_keyboard_mode(&mut self, user: User, mode: KeyboardMode) {
        self.fields.modes[user.index()] = mode;
        if mode == KeyboardMode::Host {
            self.close_keyboard(user);
        }
    }

    /// How `user` types into text fields.
    pub fn keyboard_mode(&self, user: User) -> KeyboardMode {
        self.fields.modes[user.index()]
    }

    /// Whether `user`'s on-screen keyboard is open.
    pub fn keyboard_open(&self, user: User) -> bool {
        self.fields.keyboards[user.index()].as_ref().is_some_and(|k| k.open)
    }

    /// Opens `user`'s on-screen keyboard by the field they're editing, making it the first time, and moves their
    /// focus to its first letter (with `focus_key`). Returns the key focused, or `None` when they aren't
    /// editing a field.
    pub fn open_keyboard(&mut self, user: User, focus_key: bool) -> Option<NodeId> {
        self.editing(user)?;
        if self.fields.keyboards[user.index()].is_none() {
            self.make_keyboard(user)?;
        }
        self.show_keyboard(user, true);
        let k = self.fields.keyboards[user.index()].as_ref()?;
        let first = k.keys.iter().find(|k| matches!(k.action, Action::Char('q', _)))?.node;
        if focus_key {
            self.move_focus(user, Some(first), FocusFrom::Keyboard);
        }
        Some(first)
    }

    /// Closes `user`'s on-screen keyboard, moving their focus back to the field they're editing if it was on a
    /// key. Returns whether it was open.
    pub fn close_keyboard(&mut self, user: User) -> bool {
        let Some(k) = self.fields.keyboards[user.index()].as_ref().filter(|k| k.open) else {
            return false;
        };
        let on_key = self.focused(user).is_some_and(|n| k.has(n));
        self.show_keyboard(user, false);
        if on_key {
            let field = self.editing(user);
            self.move_focus(user, field, FocusFrom::Keyboard);
        }
        true
    }

    pub(super) fn show_keyboard(&mut self, user: User, open: bool) {
        let Some(k) = self.fields.keyboards[user.index()].as_mut() else {
            return;
        };
        if k.open == open {
            return;
        }
        k.open = open;
        let root = k.root;
        self.set_class(root, "open", open);
    }

    /// Makes `user`'s on-screen keyboard, closed, as the document element's last child.
    fn make_keyboard(&mut self, user: User) -> Option<()> {
        let html = self
            .tree
            .children(self.tree.root())
            .find(|&n| self.tree.element(n).is_some())?;
        let n = user.number().to_string();
        let root = self.new_element(html, "sprig-keyboard", &[("data-user", &n)]);
        let mut rows: Vec<Vec<Action>> = LETTERS
            .iter()
            .zip(SYMBOLS)
            .map(|(l, s)| l.chars().zip(s.chars()).map(|(l, s)| Action::Char(l, s)).collect())
            .collect();
        rows[3].insert(0, Action::Shift);
        rows[3].push(Action::Backspace);
        rows.push(vec![
            Action::Symbols,
            Action::Char(',', ','),
            Action::Space,
            Action::Char('.', '.'),
            Action::Done,
        ]);
        let mut k = Keyboard {
            root,
            keys: Vec::with_capacity(44),
            open: false,
            shift: false,
            symbols: false,
        };
        for row in rows {
            let r = self.new_element(root, "sprig-keyrow", &[]);
            for action in row {
                let name = match action {
                    Action::Char(c, _) => c.to_string(),
                    Action::Shift => "shift".into(),
                    Action::Symbols => "symbols".into(),
                    Action::Backspace => "backspace".into(),
                    Action::Space => "space".into(),
                    Action::Done => "done".into(),
                };
                let node = self.new_element(r, "sprig-key", &[("tabindex", "0"), ("data-key", &name)]);
                let label = self
                    .tree
                    .create(NodeKind::Text(k.label(action).as_str().into()), Span::default());
                self.tree.append(node, label);
                k.keys.push(OsKey { node, label, action });
            }
        }
        self.fields.keyboards[user.index()] = Some(k);
        self.restructured();
        Some(())
    }

    /// Relabels `user`'s keys for Shift and the page.
    fn relabel(&mut self, user: User) {
        let Some(k) = self.fields.keyboards[user.index()].take() else {
            return;
        };
        for key in &k.keys {
            self.set_text(key.label, &k.label(key.action));
            if key.action == Action::Shift {
                self.set_class(key.node, "on", k.shift);
            }
        }
        self.fields.keyboards[user.index()] = Some(k);
    }

    /// What `user`'s on-screen key `node` does, when it's one and their keyboard is open.
    pub(super) fn os_key(&self, user: User, node: NodeId) -> Option<Action> {
        let k = self.fields.keyboards[user.index()].as_ref().filter(|k| k.open)?;
        k.keys.iter().find(|k| k.node == node).map(|k| k.action)
    }

    /// Presses one of `user`'s on-screen keys.
    pub(super) fn press_key(&mut self, user: User, action: Action) -> KeyOutcome {
        let Some(field) = self.editing(user) else {
            return KeyOutcome::Ignored;
        };
        let typed = |d: &mut Document, text: &str| {
            if d.insert_text(user, text) {
                KeyOutcome::Edited(field)
            } else {
                KeyOutcome::Pressed
            }
        };
        let u = user.index();
        match action {
            Action::Char(l, s) => {
                let Some(k) = self.fields.keyboards[u].as_mut() else {
                    return KeyOutcome::Ignored;
                };
                let c = if k.symbols {
                    s
                } else if k.shift {
                    l.to_ascii_uppercase()
                } else {
                    l
                };
                // Shift holds for one letter.
                let was_shifted = std::mem::take(&mut k.shift);
                let out = typed(self, c.encode_utf8(&mut [0; 4]));
                if was_shifted {
                    self.relabel(user);
                }
                out
            }
            Action::Space => typed(self, " "),
            Action::Backspace => self.delete(user, true, field),
            Action::Shift | Action::Symbols => {
                let Some(k) = self.fields.keyboards[u].as_mut() else {
                    return KeyOutcome::Ignored;
                };
                if action == Action::Shift {
                    k.shift = !k.shift;
                } else {
                    k.symbols = !k.symbols;
                    k.shift = false;
                }
                self.relabel(user);
                KeyOutcome::Pressed
            }
            Action::Done => {
                self.close_keyboard(user);
                KeyOutcome::Focused(field)
            }
        }
    }
}
