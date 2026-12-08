//! Keys as a browser names them, turned into what they do. Named keys (`"Enter"`, `"ArrowLeft"`) mean the
//! same on every layout. A shortcut's letter is read from `key` while the layout types Latin letters, and from
//! the physical `code` when it doesn't (`"ф"` on a Cyrillic layout is Ctrl+A's key, `KeyA`), as browsers do.
//! Ctrl+Alt and AltGr type the layout's third characters, so they're never shortcuts. Dead keys and keys an
//! input method took do nothing themselves: their text comes later.

use super::{KeyEvent, Modifiers, Response};
use crate::Document;
use crate::focus::{Key, User};

/// The navigation key a named key is, by its UI Events `key` (or `code`, for the few whose names match).
fn named(name: &str) -> Option<Key> {
    Some(match name {
        "Tab" => Key::Tab,
        "Enter" | "NumpadEnter" => Key::Enter,
        " " | "Space" | "Spacebar" => Key::Space,
        "ArrowUp" | "Up" => Key::Up,
        "ArrowDown" | "Down" => Key::Down,
        "ArrowLeft" | "Left" => Key::Left,
        "ArrowRight" | "Right" => Key::Right,
        "Backspace" => Key::Backspace,
        "Delete" | "Del" => Key::Delete,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "Escape" | "Esc" => Key::Escape,
        "Copy" => Key::Copy,
        "Cut" => Key::Cut,
        "Paste" => Key::Paste,
        _ => return None,
    })
}

/// The letter of a key for a shortcut: `key`'s, lowercased, while it's a Latin letter; else the letter of its
/// physical place (`code` `"KeyC"`), for layouts that type other scripts.
fn shortcut_letter(key: &str, code: &str) -> Option<char> {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c.is_ascii_alphabetic()
    {
        return Some(c.to_ascii_lowercase());
    }
    let c = code.strip_prefix("Key")?;
    let mut chars = c.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() => Some(c.to_ascii_lowercase()),
        _ => None,
    }
}

/// What a key does, with whether Shift extends a selection with it: `None` for keys that type (their text comes
/// as [`crate::Input::Text`]) or are the host's.
pub(super) fn action(key: &str, code: &str, mods: Modifiers) -> Option<(Key, bool)> {
    let shift = mods.shift;
    let k = match key {
        "" | "Unidentified" => named(code),
        _ => named(key),
    };
    // Word moves: Ctrl, or Option (Alt) on a Mac; Command moves to the ends.
    let word = (mods.ctrl || mods.alt) && !mods.meta && !mods.alt_graph;
    if let Some(k) = k {
        let k = match k {
            Key::Left if mods.meta => Key::Home,
            Key::Right if mods.meta => Key::End,
            Key::Left if word => Key::WordLeft,
            Key::Right if word => Key::WordRight,
            Key::Backspace if word => Key::BackspaceWord,
            Key::Delete if word => Key::DeleteWord,
            // Shift+Delete cuts, as on Windows.
            Key::Delete if shift && !mods.shortcut() => return Some((Key::Cut, false)),
            // Tab and Space with Ctrl, Alt or Command are the host's (switching windows, tabs or input sources).
            Key::Tab | Key::Space if mods.ctrl || mods.alt || mods.meta => return None,
            k => k,
        };
        return Some((k, shift));
    }
    match key {
        // Ctrl+Insert copies and Shift+Insert pastes, as on Windows.
        "Insert" if mods.shortcut() => return Some((Key::Copy, false)),
        "Insert" if shift => return Some((Key::Paste, false)),
        _ => {}
    }
    if !mods.shortcut() {
        return None;
    }
    let k = match shortcut_letter(key, code)? {
        'a' => Key::SelectAll,
        'c' => Key::Copy,
        'x' => Key::Cut,
        'v' => Key::Paste,
        _ => return None,
    };
    Some((k, false))
}

/// Whether a key types into a field, or waits to: a character without a shortcut's modifiers, a dead key, or
/// a key an input method took. While a user edits a field these are taken, so a game doesn't act on them too.
fn types(k: &KeyEvent<'_>) -> bool {
    let mut chars = k.key.chars();
    let one = chars.next().is_some() && chars.next().is_none();
    (one && !k.mods.shortcut()) || matches!(k.key, "Dead" | "Process" | "Compose" | "AllCandidates")
}

impl Document {
    /// A key of `user`'s, as a browser names it.
    pub(super) fn key_event(&mut self, user: User, k: KeyEvent<'_>) -> Response {
        if let Some((key, shift)) = action(k.key, k.code, k.mods) {
            // While the user's on-screen keyboard is open, their real keyboard still types into the field.
            if k.down
                && self.keyboard_open(user)
                && let Some(out) = self.typed_key(user, key, shift)
            {
                return Response::taken(out);
            }
            let r = self.nav(user, key, k.down, shift);
            if r.taken {
                return r;
            }
        }
        Response::over(k.down && self.editing(user).is_some() && types(&k))
    }
}
