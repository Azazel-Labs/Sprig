//! Godot's input events as Sprig's: the mouse, the wheel, keys and the text they type, and the cursor shape and
//! clipboard back.

use godot::classes::control::CursorShape;
use godot::classes::{DisplayServer, InputEvent, InputEventKey, InputEventMouseButton, InputEventMouseMotion};
use godot::global::{Key, MouseButton};
use godot::obj::EngineEnum;
use godot::prelude::*;
use sprig::{Button, Document, Input, KeyEvent, Modifiers, Pointer, Response, User, WHEEL_LINE};

/// Sends `event` to `doc`, with positions in the view's pixels turned into CSS pixels by `scale`: the responses
/// of what it sent (none for an event Sprig has no use for).
pub fn forward(doc: &mut Document, event: &Gd<InputEvent>, scale: f32) -> Vec<Response> {
    let css = |p: Vector2| (p.x / scale, p.y / scale);
    let user = User::FIRST;
    if let Ok(m) = event.clone().try_cast::<InputEventMouseMotion>() {
        let (x, y) = css(m.get_position());
        return vec![doc.input(user, Input::PointerMove(Pointer::mouse(x, y)))];
    }
    if let Ok(b) = event.clone().try_cast::<InputEventMouseButton>() {
        let (x, y) = css(b.get_position());
        let index = b.get_button_index();
        // A notch is `factor` of one on a touchpad's fine scrolling; 0 means a whole one.
        let notches = if b.get_factor() > 0.0 { b.get_factor() } else { 1.0 };
        let line = notches * WHEEL_LINE;
        let wheel = match index {
            MouseButton::WHEEL_UP => Some((0.0, -line)),
            MouseButton::WHEEL_DOWN => Some((0.0, line)),
            MouseButton::WHEEL_LEFT => Some((-line, 0.0)),
            MouseButton::WHEEL_RIGHT => Some((line, 0.0)),
            _ => None,
        };
        if let Some((dx, dy)) = wheel {
            if !b.is_pressed() {
                return Vec::new();
            }
            // Shift turns a vertical wheel sideways, as browsers on Windows and Linux do.
            let (dx, dy) = if b.is_shift_pressed() && dx == 0.0 {
                (dy, 0.0)
            } else {
                (dx, dy)
            };
            let moved = doc.input(user, Input::PointerMove(Pointer::mouse(x, y)));
            return vec![moved, doc.input(user, Input::Wheel { dx, dy })];
        }
        let button = match index {
            MouseButton::LEFT => Button::Primary,
            MouseButton::RIGHT => Button::Secondary,
            MouseButton::MIDDLE => Button::Middle,
            MouseButton::XBUTTON1 => Button::Back,
            MouseButton::XBUTTON2 => Button::Forward,
            _ => return Vec::new(),
        };
        let pointer = Pointer::mouse(x, y);
        let input = if b.is_pressed() {
            Input::PointerDown { pointer, button }
        } else {
            Input::PointerUp { pointer, button }
        };
        return vec![doc.input(user, input)];
    }
    if let Ok(k) = event.clone().try_cast::<InputEventKey>() {
        let mods = Modifiers::new(
            k.is_shift_pressed(),
            k.is_ctrl_pressed(),
            k.is_alt_pressed(),
            k.is_meta_pressed(),
        );
        let typed = char::from_u32(k.get_unicode()).filter(|c| !c.is_control());
        let key = key_name(k.get_keycode(), typed);
        let code = code_name(k.get_physical_keycode());
        let event = if k.is_pressed() {
            KeyEvent::down(&key, code)
        } else {
            KeyEvent::up(&key, code)
        };
        let mut out = vec![doc.input(user, Input::Key(event.with_mods(mods).repeated(k.is_echo())))];
        // The text a key types follows it, unless Ctrl or Command made it a shortcut.
        if let Some(c) = typed.filter(|_| k.is_pressed() && !mods.ctrl && !mods.meta) {
            let mut buf = [0u8; 4];
            out.push(doc.input(user, Input::Text(c.encode_utf8(&mut buf))));
        }
        return out;
    }
    Vec::new()
}

/// What a key means, as the UI Events spec names it: the character it types, or the key's name.
fn key_name(key: Key, typed: Option<char>) -> String {
    let named = match key {
        Key::ESCAPE => "Escape",
        Key::TAB | Key::BACKTAB => "Tab",
        Key::BACKSPACE => "Backspace",
        Key::ENTER | Key::KP_ENTER => "Enter",
        Key::INSERT => "Insert",
        Key::DELETE => "Delete",
        Key::PAUSE => "Pause",
        Key::PRINT => "PrintScreen",
        Key::HOME => "Home",
        Key::END => "End",
        Key::LEFT => "ArrowLeft",
        Key::UP => "ArrowUp",
        Key::RIGHT => "ArrowRight",
        Key::DOWN => "ArrowDown",
        Key::PAGEUP => "PageUp",
        Key::PAGEDOWN => "PageDown",
        Key::SHIFT => "Shift",
        Key::CTRL => "Control",
        Key::META => "Meta",
        Key::ALT => "Alt",
        Key::CAPSLOCK => "CapsLock",
        Key::NUMLOCK => "NumLock",
        Key::SCROLLLOCK => "ScrollLock",
        Key::MENU => "ContextMenu",
        k if (Key::F1.ord()..=Key::F12.ord()).contains(&k.ord()) => {
            return format!("F{}", k.ord() - Key::F1.ord() + 1);
        }
        _ => "",
    };
    if !named.is_empty() {
        return named.to_owned();
    }
    if let Some(c) = typed {
        return c.to_string();
    }
    // A shortcut's letter (Ctrl+A types nothing): Godot's key codes for letters and digits are their ASCII.
    match u8::try_from(key.ord()) {
        Ok(b) if b.is_ascii_alphanumeric() || b == b' ' => (b as char).to_ascii_lowercase().to_string(),
        _ => "Unidentified".to_owned(),
    }
}

/// Which key it is on a US keyboard, as the UI Events spec names it: Godot's physical key codes are the US
/// layout's.
fn code_name(key: Key) -> &'static str {
    const LETTERS: [&str; 26] = [
        "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK", "KeyL", "KeyM", "KeyN",
        "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV", "KeyW", "KeyX", "KeyY", "KeyZ",
    ];
    const DIGITS: [&str; 10] = [
        "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9",
    ];
    let ord = key.ord();
    if (Key::A.ord()..=Key::Z.ord()).contains(&ord) {
        return LETTERS[(ord - Key::A.ord()) as usize];
    }
    if (Key::KEY_0.ord()..=Key::KEY_9.ord()).contains(&ord) {
        return DIGITS[(ord - Key::KEY_0.ord()) as usize];
    }
    match key {
        Key::SPACE => "Space",
        Key::ENTER => "Enter",
        Key::KP_ENTER => "NumpadEnter",
        Key::TAB | Key::BACKTAB => "Tab",
        Key::BACKSPACE => "Backspace",
        Key::ESCAPE => "Escape",
        Key::DELETE => "Delete",
        Key::INSERT => "Insert",
        Key::HOME => "Home",
        Key::END => "End",
        Key::PAGEUP => "PageUp",
        Key::PAGEDOWN => "PageDown",
        Key::LEFT => "ArrowLeft",
        Key::RIGHT => "ArrowRight",
        Key::UP => "ArrowUp",
        Key::DOWN => "ArrowDown",
        Key::SHIFT => "ShiftLeft",
        Key::CTRL => "ControlLeft",
        Key::ALT => "AltLeft",
        Key::META => "MetaLeft",
        Key::MINUS => "Minus",
        Key::EQUAL => "Equal",
        Key::COMMA => "Comma",
        Key::PERIOD => "Period",
        Key::SLASH => "Slash",
        Key::SEMICOLON => "Semicolon",
        Key::APOSTROPHE => "Quote",
        Key::BRACKETLEFT => "BracketLeft",
        Key::BRACKETRIGHT => "BracketRight",
        Key::BACKSLASH => "Backslash",
        Key::QUOTELEFT => "Backquote",
        _ => "",
    }
}

/// Godot's cursor shape for a CSS `cursor` value.
pub fn cursor_shape(css: &str) -> CursorShape {
    match css {
        "pointer" => CursorShape::POINTING_HAND,
        "text" | "vertical-text" => CursorShape::IBEAM,
        "wait" => CursorShape::WAIT,
        "progress" => CursorShape::BUSY,
        "crosshair" | "cell" => CursorShape::CROSS,
        "move" | "all-scroll" => CursorShape::MOVE,
        "grab" | "grabbing" => CursorShape::DRAG,
        "not-allowed" | "no-drop" => CursorShape::FORBIDDEN,
        "help" | "context-menu" => CursorShape::HELP,
        "ew-resize" | "e-resize" | "w-resize" | "col-resize" => CursorShape::HSIZE,
        "ns-resize" | "n-resize" | "s-resize" | "row-resize" => CursorShape::VSIZE,
        "nesw-resize" | "ne-resize" | "sw-resize" => CursorShape::BDIAGSIZE,
        "nwse-resize" | "nw-resize" | "se-resize" => CursorShape::FDIAGSIZE,
        _ => CursorShape::ARROW,
    }
}

/// The system clipboard, through Godot's DisplayServer, for [`Document::set_clipboard`].
pub struct GodotClipboard;

impl sprig::Clipboard for GodotClipboard {
    fn get_text(&mut self) -> Option<String> {
        let ds = DisplayServer::singleton();
        ds.clipboard_has().then(|| ds.clipboard_get().to_string())
    }

    fn set_text(&mut self, text: &str) {
        DisplayServer::singleton().clipboard_set(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_their_ui_events_names() {
        assert_eq!(key_name(Key::LEFT, None), "ArrowLeft");
        assert_eq!(key_name(Key::F5, None), "F5");
        assert_eq!(key_name(Key::A, Some('A')), "A");
        assert_eq!(key_name(Key::A, None), "a");
        assert_eq!(key_name(Key::NONE, None), "Unidentified");
        assert_eq!(code_name(Key::Q), "KeyQ");
        assert_eq!(code_name(Key::KEY_7), "Digit7");
        assert_eq!(code_name(Key::SPACE), "Space");
    }

    #[test]
    fn cursors_map_to_shapes() {
        assert_eq!(cursor_shape("pointer"), CursorShape::POINTING_HAND);
        assert_eq!(cursor_shape("auto"), CursorShape::ARROW);
    }
}
