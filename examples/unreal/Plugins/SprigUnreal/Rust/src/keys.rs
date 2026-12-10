//! Unreal's keys, by `FKey` name, as the UI Events names Sprig takes: the key (`"a"`, `"Enter"`,
//! `"ArrowLeft"`) and its code (`"KeyA"`, `"Enter"`, `"ArrowLeft"`).

/// The UI Events key and code of Unreal key `name` (`FKey::GetFName`), given the character it types on the
/// user's layout (`character`, empty when none) and whether Shift is held.
pub fn key_names(name: &str, character: &str, shift: bool) -> (String, &'static str) {
    if let Some(named) = named_key(name) {
        return (named.0.to_string(), named.1);
    }
    // Letters: lower case unless Shift is held.
    if name.len() == 1 {
        let c = name.as_bytes()[0];
        if c.is_ascii_uppercase() {
            let key = if shift { c } else { c.to_ascii_lowercase() };
            return ((key as char).to_string(), LETTER_CODES[(c - b'A') as usize]);
        }
    }
    if let Some(digit) = DIGITS.iter().position(|&d| d == name) {
        let key = typed(character).unwrap_or_else(|| digit.to_string());
        return (key, DIGIT_CODES[digit]);
    }
    if let Some(digit) = NUMPAD.iter().position(|&d| d == name) {
        return (digit.to_string(), NUMPAD_CODES[digit]);
    }
    if let Some(&(_, key, code)) = PUNCTUATION.iter().find(|(n, _, _)| *n == name) {
        return (typed(character).unwrap_or_else(|| key.to_string()), code);
    }
    if let Some(f) = name.strip_prefix('F')
        && let Ok(n @ 1..=24) = f.parse::<usize>()
    {
        return (name.to_string(), F_CODES[n - 1]);
    }
    // Anything else types what it types, if anything.
    (typed(character).unwrap_or_else(|| "Unidentified".to_string()), "")
}

/// The character typed, when it's one that prints.
fn typed(character: &str) -> Option<String> {
    let mut chars = character.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() => Some(c.to_string()),
        _ => None,
    }
}

/// Keys whose name doesn't depend on the layout: (key, code).
fn named_key(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "Enter" => ("Enter", "Enter"),
        "Escape" => ("Escape", "Escape"),
        "Tab" => ("Tab", "Tab"),
        "BackSpace" => ("Backspace", "Backspace"),
        "SpaceBar" => (" ", "Space"),
        "Delete" => ("Delete", "Delete"),
        "Insert" => ("Insert", "Insert"),
        "Home" => ("Home", "Home"),
        "End" => ("End", "End"),
        "PageUp" => ("PageUp", "PageUp"),
        "PageDown" => ("PageDown", "PageDown"),
        "Left" => ("ArrowLeft", "ArrowLeft"),
        "Right" => ("ArrowRight", "ArrowRight"),
        "Up" => ("ArrowUp", "ArrowUp"),
        "Down" => ("ArrowDown", "ArrowDown"),
        "LeftShift" => ("Shift", "ShiftLeft"),
        "RightShift" => ("Shift", "ShiftRight"),
        "LeftControl" => ("Control", "ControlLeft"),
        "RightControl" => ("Control", "ControlRight"),
        "LeftAlt" => ("Alt", "AltLeft"),
        "RightAlt" => ("Alt", "AltRight"),
        "LeftCommand" => ("Meta", "MetaLeft"),
        "RightCommand" => ("Meta", "MetaRight"),
        "CapsLock" => ("CapsLock", "CapsLock"),
        "NumLock" => ("NumLock", "NumLock"),
        "ScrollLock" => ("ScrollLock", "ScrollLock"),
        "Pause" => ("Pause", "Pause"),
        "Multiply" => ("*", "NumpadMultiply"),
        "Add" => ("+", "NumpadAdd"),
        "Subtract" => ("-", "NumpadSubtract"),
        "Decimal" => (".", "NumpadDecimal"),
        "Divide" => ("/", "NumpadDivide"),
        _ => return None,
    })
}

const LETTER_CODES: [&str; 26] = [
    "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK", "KeyL", "KeyM", "KeyN",
    "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV", "KeyW", "KeyX", "KeyY", "KeyZ",
];
const DIGITS: [&str; 10] = [
    "Zero", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine",
];
const DIGIT_CODES: [&str; 10] = [
    "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9",
];
const NUMPAD: [&str; 10] = [
    "NumPadZero",
    "NumPadOne",
    "NumPadTwo",
    "NumPadThree",
    "NumPadFour",
    "NumPadFive",
    "NumPadSix",
    "NumPadSeven",
    "NumPadEight",
    "NumPadNine",
];
const NUMPAD_CODES: [&str; 10] = [
    "Numpad0", "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6", "Numpad7", "Numpad8", "Numpad9",
];
/// Punctuation keys: (Unreal's name, the US layout's key, code).
const PUNCTUATION: [(&str, &str, &str); 11] = [
    ("Semicolon", ";", "Semicolon"),
    ("Equals", "=", "Equal"),
    ("Comma", ",", "Comma"),
    ("Hyphen", "-", "Minus"),
    ("Underscore", "_", "Minus"),
    ("Period", ".", "Period"),
    ("Slash", "/", "Slash"),
    ("Tilde", "`", "Backquote"),
    ("LeftBracket", "[", "BracketLeft"),
    ("Backslash", "\\", "Backslash"),
    ("RightBracket", "]", "BracketRight"),
];
const F_CODES: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15", "F16", "F17",
    "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

#[cfg(test)]
mod tests {
    use super::key_names;

    #[test]
    fn unreal_keys_become_ui_events_names() {
        let k = |name, character, shift| {
            let (key, code) = key_names(name, character, shift);
            (key, code.to_string())
        };
        let ui = |key: &str, code: &str| (key.to_string(), code.to_string());
        assert_eq!(k("A", "A", false), ui("a", "KeyA"));
        assert_eq!(k("A", "A", true), ui("A", "KeyA"));
        assert_eq!(k("Left", "", false), ui("ArrowLeft", "ArrowLeft"));
        assert_eq!(k("BackSpace", "\u{8}", false), ui("Backspace", "Backspace"));
        assert_eq!(k("SpaceBar", " ", false), ui(" ", "Space"));
        assert_eq!(k("One", "1", false), ui("1", "Digit1"));
        assert_eq!(k("NumPadSeven", "", false), ui("7", "Numpad7"));
        assert_eq!(k("Semicolon", "", false), ui(";", "Semicolon"));
        assert_eq!(k("F5", "", false), ui("F5", "F5"));
        assert_eq!(k("Gamepad_FaceButton_Bottom", "", false), ui("Unidentified", ""));
    }
}
