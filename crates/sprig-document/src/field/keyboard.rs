//! Sprig's own on-screen keyboards: one per user, made the first time it opens, placed by the field they're
//! editing, with keys that type into it. Its keys follow the field's [`TextInputHints`]: letters (with `@`, or
//! `/` and `.com`, for an address), or a pad of digits; its Enter key is labeled and acts as `enterkeyhint`
//! says; and Shift turns on by itself as `autocapitalize` says. Moving to a field that wants other keys makes
//! only the rows that differ afresh.

use sprig_dom::{NodeId, NodeKind, Span};

use super::{Action, Capitalize, EnterKey, InputMode, KeyRow, Keyboard, KeyboardMode, OsKey, Shift, TextInputHints};
use crate::Document;
use crate::focus::{FocusFrom, KeyOutcome, User};

/// The letters page's rows of characters, and the symbols page's, key for key.
const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"];
const SYMBOLS: [&str; 4] = ["1234567890", "!@#$%^&*()", "-_=+;:'\"/", "<>\\|~`?"];

/// The decimal point a decimal pad types. Sprig has no locale to take another from.
const DECIMAL_POINT: char = '.';

/// The rows of keys for a field of `mode`.
fn layout(mode: InputMode) -> Vec<Vec<Action>> {
    let key = |c: char| Action::Char(c, c);
    let digits = |s: &str| s.chars().map(key).collect::<Vec<_>>();
    let pad = |mut last: Vec<Vec<Action>>| {
        let mut rows = vec![digits("123"), digits("456"), digits("789")];
        rows.append(&mut last);
        rows
    };
    match mode {
        InputMode::Numeric => pad(vec![vec![Action::Enter, key('0'), Action::Backspace]]),
        InputMode::Decimal => pad(vec![
            vec![key(DECIMAL_POINT), key('0'), Action::Backspace],
            vec![Action::Enter],
        ]),
        InputMode::Number => pad(vec![
            vec![key(DECIMAL_POINT), key('0'), Action::Backspace],
            vec![key('-'), Action::Enter],
        ]),
        InputMode::Tel => pad(vec![
            vec![key('*'), key('0'), key('#')],
            vec![key('+'), Action::Backspace, Action::Enter],
        ]),
        _ => {
            let mut rows: Vec<Vec<Action>> = LETTERS
                .iter()
                .zip(SYMBOLS)
                .map(|(l, s)| l.chars().zip(s.chars()).map(|(l, s)| Action::Char(l, s)).collect())
                .collect();
            rows[3].insert(0, Action::Shift);
            rows[3].push(Action::Backspace);
            rows.push(match mode {
                InputMode::Email => vec![Action::Symbols, key('@'), Action::Space, key('.'), Action::Enter],
                InputMode::Url => vec![Action::Symbols, key('/'), Action::Text(".com"), key('.'), Action::Enter],
                _ => vec![Action::Symbols, key(','), Action::Space, key('.'), Action::Enter],
            });
            rows
        }
    }
}

/// What the Enter key of a field with `hints` does: as its `enterkeyhint` says, else Search in a search field,
/// else Done.
pub(super) fn enter_kind(hints: TextInputHints) -> EnterKey {
    match hints.enter {
        EnterKey::Default if hints.mode == InputMode::Search => EnterKey::Search,
        EnterKey::Default => EnterKey::Done,
        e => e,
    }
}

/// What an Enter key that does `enter` says.
pub(super) fn enter_label(enter: EnterKey) -> &'static str {
    match enter {
        EnterKey::Default | EnterKey::Done => "Done",
        EnterKey::Enter => "Enter",
        EnterKey::Go => "Go",
        EnterKey::Next => "Next",
        EnterKey::Previous => "Prev",
        EnterKey::Search => "Search",
        EnterKey::Send => "Send",
    }
}

/// A key's `data-key`: its character or text, or what it does.
fn key_name(action: Action) -> String {
    match action {
        Action::Char(c, _) => c.to_string(),
        Action::Text(t) => t.into(),
        Action::Shift => "shift".into(),
        Action::Symbols => "symbols".into(),
        Action::Backspace => "backspace".into(),
        Action::Space => "space".into(),
        Action::Enter => "enter".into(),
    }
}

/// Whether letters typed after `before` start capitalized, as `capitalize` says; `None` when it leaves Shift to
/// the user.
fn auto_shift(capitalize: Capitalize, before: &str) -> Option<Shift> {
    let start = |at: bool| if at { Shift::Once } else { Shift::Off };
    match capitalize {
        Capitalize::Default | Capitalize::None => None,
        Capitalize::Characters => Some(Shift::Locked),
        Capitalize::Words => Some(start(before.chars().next_back().is_none_or(char::is_whitespace))),
        Capitalize::Sentences => {
            let text = before.trim_end();
            let spaced = text.len() < before.len();
            Some(start(
                text.is_empty() || before.ends_with('\n') || (spaced && text.ends_with(['.', '!', '?'])),
            ))
        }
    }
}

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

    /// Opens `user`'s on-screen keyboard by the field they're editing, with the keys the field wants (see
    /// [`Document::input_hints`]), making it the first time, and moves their focus to its first letter or digit
    /// (with `focus_key`). Returns that key, or `None` when they aren't editing a field or it wants no keyboard
    /// ([`InputMode::None`]).
    pub fn open_keyboard(&mut self, user: User, focus_key: bool) -> Option<NodeId> {
        let hints = self.input_hints(user)?;
        if hints.mode == InputMode::None {
            return None;
        }
        if self.fields.keyboards[user.index()].is_none() {
            self.make_keyboard(user)?;
        }
        self.fit_keyboard(user, hints);
        self.show_keyboard(user, true);
        let first = self.first_key(user)?;
        if focus_key {
            self.move_focus(user, Some(first), FocusFrom::Keyboard);
        }
        Some(first)
    }

    /// The key of `user`'s keyboard their focus starts on: its first letter, else its first digit.
    fn first_key(&self, user: User) -> Option<NodeId> {
        let k = self.fields.keyboards[user.index()].as_ref()?;
        let char_key = |letter: bool| {
            k.keys()
                .find(|k| matches!(k.action, Action::Char(c, _) if !letter || c.is_alphabetic()))
                .map(|k| k.node)
        };
        char_key(true).or_else(|| char_key(false))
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

    /// Makes `user`'s on-screen keyboard, closed and without keys, as the document element's last child.
    fn make_keyboard(&mut self, user: User) -> Option<()> {
        let html = self
            .tree
            .children(self.tree.root())
            .find(|&n| self.tree.element(n).is_some())?;
        let n = user.number().to_string();
        let root = self.new_element(html, "sprig-keyboard", &[("data-user", &n)]);
        self.fields.keyboards[user.index()] = Some(Keyboard {
            root,
            rows: Vec::new(),
            mode: InputMode::None,
            enter: EnterKey::Default,
            open: false,
            shift: Shift::Off,
            symbols: false,
        });
        self.restructured();
        Some(())
    }

    /// Gives `user`'s keyboard the keys a field with `hints` wants: the rows that differ from its own are made
    /// afresh (a focused key among them hands the focus to the first key), its Enter key is relabeled, and Shift
    /// set as the field's `autocapitalize` says.
    fn fit_keyboard(&mut self, user: User, hints: TextInputHints) {
        let u = user.index();
        let Some(mut k) = self.fields.keyboards[u].take() else {
            return;
        };
        let rows = layout(hints.mode);
        let same = |r: &KeyRow, actions: &[Action]| r.keys.iter().map(|k| k.action).eq(actions.iter().copied());
        let stale: Vec<usize> = (0..k.rows.len().max(rows.len()))
            .filter(|&i| match (k.rows.get(i), rows.get(i)) {
                (Some(r), Some(a)) => !same(r, a),
                _ => true,
            })
            .collect();
        let refocus = !stale.is_empty()
            && self.focused(user).is_some_and(|n| {
                stale
                    .iter()
                    .any(|&i| k.rows.get(i).is_some_and(|r| r.keys.iter().any(|k| k.node == n)))
            });
        if refocus {
            // Out of the keys about to go, onto the field, which goes on being edited.
            let field = self.editing(user);
            self.move_focus(user, field, FocusFrom::Keyboard);
        }
        let mode_changed = k.mode != hints.mode;
        k.mode = hints.mode;
        k.enter = enter_kind(hints);
        if hints.mode.is_pad() {
            k.symbols = false;
            k.shift = Shift::Off;
        }
        for &i in &stale {
            let Some(actions) = rows.get(i) else { continue };
            let before = k.rows.get(i).map(|r| r.node);
            let row = self.make_row(&k, k.root, before, actions);
            match k.rows.get_mut(i) {
                Some(slot) => {
                    let old = std::mem::replace(slot, row);
                    // Its keys and their text go with it.
                    let _ = self.remove(old.node);
                }
                None => k.rows.push(row),
            }
        }
        while k.rows.len() > rows.len() {
            let old = k.rows.pop().expect("a row past the layout's");
            let _ = self.remove(old.node);
        }
        let root = k.root;
        self.fields.keyboards[u] = Some(k);
        if mode_changed {
            self.set_attr(root, "data-mode", Some(hints.mode.name()));
        }
        self.shift_for_caret(user);
        self.relabel(user);
        if refocus && let Some(first) = self.first_key(user) {
            self.move_focus(user, Some(first), FocusFrom::Keyboard);
        }
    }

    /// Makes a row of keys doing `actions`, labeled as keyboard `k` is now, in `root` before its child `before`
    /// (at its end with `None`).
    fn make_row(&mut self, k: &Keyboard, root: NodeId, before: Option<NodeId>, actions: &[Action]) -> KeyRow {
        let node = self.build_element("sprig-keyrow", &[]);
        match before {
            Some(b) => self.tree.insert_before(b, node),
            None => self.tree.append(root, node),
        }
        let mut keys = Vec::with_capacity(actions.len());
        for &action in actions {
            let name = key_name(action);
            let key = if action == Action::Enter {
                let enter = k.enter.name();
                self.new_element(
                    node,
                    "sprig-key",
                    &[("tabindex", "0"), ("data-key", &name), ("data-enter", enter)],
                )
            } else {
                self.new_element(node, "sprig-key", &[("tabindex", "0"), ("data-key", &name)])
            };
            let label = self
                .tree
                .create(NodeKind::Text(k.label(action).as_str().into()), Span::default());
            self.tree.append(key, label);
            keys.push(OsKey {
                node: key,
                label,
                action,
            });
        }
        self.added(root, node, false);
        KeyRow { node, keys }
    }

    /// Fits the open on-screen keyboards to the fields they type into, after something those fields' hints are
    /// read from changed: a field that now wants no keyboard closes its.
    pub(crate) fn refit_keyboards(&mut self) {
        for u in 0..self.fields.keyboards.len() {
            let Some(user) = User::new(u as u8 + 1) else { continue };
            if !self.keyboard_open(user) {
                continue;
            }
            match self.input_hints(user) {
                Some(h) if h.mode != InputMode::None => self.fit_keyboard(user, h),
                _ => {
                    self.close_keyboard(user);
                }
            }
        }
    }

    /// Sets `user`'s Shift as the field's `autocapitalize` says for where their caret is. Returns whether it
    /// changed.
    fn shift_for_caret(&mut self, user: User) -> bool {
        let Some(e) = self.selection(user) else { return false };
        let Some(hints) = self.input_hints_of(e.field) else {
            return false;
        };
        let Some(before) = self.value(e.field).map(|v| &v[..e.range().start]) else {
            return false;
        };
        let want = auto_shift(hints.capitalize, before);
        let Some(k) = self.fields.keyboards[user.index()].as_mut() else {
            return false;
        };
        // Only `characters` locks Shift: a field that doesn't ask for it unlocks it.
        let want = want.or((k.shift == Shift::Locked).then_some(Shift::Off));
        match want {
            Some(s) if !k.mode.is_pad() && s != k.shift => {
                k.shift = s;
                true
            }
            _ => false,
        }
    }

    /// Relabels `user`'s keys for Shift, the page and the Enter key.
    fn relabel(&mut self, user: User) {
        let Some(k) = self.fields.keyboards[user.index()].take() else {
            return;
        };
        for key in k.keys() {
            self.set_text(key.label, &k.label(key.action));
            match key.action {
                Action::Shift => {
                    self.set_class(key.node, "on", k.shift != Shift::Off);
                    self.set_class(key.node, "locked", k.shift == Shift::Locked);
                }
                Action::Enter => {
                    self.set_attr(key.node, "data-enter", Some(k.enter.name()));
                }
                _ => {}
            }
        }
        self.fields.keyboards[user.index()] = Some(k);
    }

    /// What `user`'s on-screen key `node` does, when it's one and their keyboard is open.
    pub(super) fn os_key(&self, user: User, node: NodeId) -> Option<Action> {
        let k = self.fields.keyboards[user.index()].as_ref().filter(|k| k.open)?;
        k.keys().find(|k| k.node == node).map(|k| k.action)
    }

    /// Presses one of `user`'s on-screen keys.
    pub(super) fn press_key(&mut self, user: User, action: Action) -> KeyOutcome {
        let Some(field) = self.editing(user) else {
            return KeyOutcome::Ignored;
        };
        let u = user.index();
        let typed = |d: &mut Document, text: &str| {
            let out = if d.insert_text(user, text) {
                KeyOutcome::Edited(field)
            } else {
                KeyOutcome::Pressed
            };
            if d.shift_for_caret(user) {
                d.relabel(user);
            }
            out
        };
        match action {
            Action::Char(l, s) => {
                let Some(k) = self.fields.keyboards[u].as_mut() else {
                    return KeyOutcome::Ignored;
                };
                let c = if k.symbols {
                    s
                } else if k.shift != Shift::Off {
                    l.to_ascii_uppercase()
                } else {
                    l
                };
                // Shift holds for one letter, unless it's locked.
                let was_once = k.shift == Shift::Once;
                if was_once {
                    k.shift = Shift::Off;
                }
                let out = typed(self, c.encode_utf8(&mut [0; 4]));
                if was_once {
                    self.relabel(user);
                }
                out
            }
            Action::Text(t) => typed(self, t),
            Action::Space => typed(self, " "),
            Action::Backspace => {
                let out = self.delete(user, true, field);
                if self.shift_for_caret(user) {
                    self.relabel(user);
                }
                out
            }
            Action::Shift | Action::Symbols => {
                let Some(k) = self.fields.keyboards[u].as_mut() else {
                    return KeyOutcome::Ignored;
                };
                if action == Action::Shift {
                    k.shift = if k.shift == Shift::Off { Shift::Once } else { Shift::Off };
                } else {
                    k.symbols = !k.symbols;
                    k.shift = Shift::Off;
                }
                self.relabel(user);
                KeyOutcome::Pressed
            }
            Action::Enter => self.press_enter(user, field),
        }
    }

    /// The on-screen Enter key of `user`, editing `field`: it closes the keyboard (Done), submits the field (Go,
    /// Search, Send, and Enter in a one-line field), types a line break (Enter in a text area), or moves the focus
    /// on or back (Next, Previous).
    fn press_enter(&mut self, user: User, field: NodeId) -> KeyOutcome {
        let hints = self.input_hints_of(field).unwrap_or_default();
        match enter_kind(hints) {
            EnterKey::Next => self.move_on(user, false),
            EnterKey::Previous => self.move_on(user, true),
            EnterKey::Enter if hints.multiline => {
                let out = self.type_line_break(user, field);
                if self.shift_for_caret(user) {
                    self.relabel(user);
                }
                out
            }
            e if e.submits() => {
                self.close_keyboard(user);
                KeyOutcome::Submitted(field)
            }
            _ => {
                self.close_keyboard(user);
                KeyOutcome::Focused(field)
            }
        }
    }

    /// Moves `user`'s focus on from the field they're editing (`back`: back), as Tab (Shift+Tab) does, for an
    /// Enter key that says Next (Previous). Their on-screen keyboard closes, and opens again by the field the
    /// focus lands on, with the focus on its first key if it was on one.
    pub(super) fn move_on(&mut self, user: User, back: bool) -> KeyOutcome {
        let on_key = self.focused(user).is_some_and(|n| self.os_key(user, n).is_some());
        self.close_keyboard(user);
        let Some(to) = self.focus_next(user, back) else {
            return KeyOutcome::Pressed;
        };
        if self.keyboard_mode(user) == KeyboardMode::OnScreen
            && self.editing(user) == Some(to)
            && let Some(key) = self.open_keyboard(user, on_key)
            && on_key
        {
            return KeyOutcome::Focused(key);
        }
        KeyOutcome::Focused(to)
    }
}
