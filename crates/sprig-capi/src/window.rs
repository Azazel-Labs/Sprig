//! ## A host's window
//!
//! Help for a host that has a window of its own. The UI Events name of a key from GLFW's, SDL's or Win32's codes,
//! for [`sprig_document_key`](crate::document::sprig_document_key); and the density of the screen a native window
//! is on, for [`sprig_document_set_screen_density`](crate::document::sprig_document_set_screen_density).
//!
//! A key's name is what it means on a US layout: GLFW and Win32 name keys by where they are, so `;` on a layout
//! that puts another character there comes back as `";"`. Shortcuts care about letters, which come back lower
//! case. What a key types is sent as text, from the system's character events, with
//! [`sprig_document_text`](crate::document::sprig_document_text). Every name is valid for as long as the library
//! is loaded, and NUL-terminated; a code with no name gives an empty string.

use std::ffi::c_void;

use crate::document::{SPRIG_DENSITY_MEASURED, SPRIG_DENSITY_UNKNOWN};
use crate::ffi::{SprigStr, guard, put};

/// The printable ASCII characters, from space to `~`, each followed by a NUL byte.
const ASCII: &str = match std::str::from_utf8(&ascii()) {
    Ok(s) => s,
    Err(_) => panic!("ASCII is UTF-8"),
};

const fn ascii() -> [u8; 190] {
    let mut out = [0u8; 190];
    let mut i = 0;
    while i < 95 {
        out[i * 2] = b' ' + i as u8;
        i += 1;
    }
    out
}

/// A name with its NUL byte.
fn name(s: &'static str) -> SprigStr {
    SprigStr::of_terminated(s)
}

/// The name of printable ASCII `c`; letters lower case.
fn char_name(c: u8) -> SprigStr {
    let c = c.to_ascii_lowercase();
    if !(b' '..=b'~').contains(&c) {
        return SprigStr::EMPTY;
    }
    let i = usize::from(c - b' ') * 2;
    name(&ASCII[i..i + 2])
}

/// F1 to F24, each followed by a NUL byte.
const F: [&str; 24] = [
    "F1\0", "F2\0", "F3\0", "F4\0", "F5\0", "F6\0", "F7\0", "F8\0", "F9\0", "F10\0", "F11\0", "F12\0", "F13\0",
    "F14\0", "F15\0", "F16\0", "F17\0", "F18\0", "F19\0", "F20\0", "F21\0", "F22\0", "F23\0", "F24\0",
];

fn f_key(n: i32) -> SprigStr {
    usize::try_from(n - 1)
        .ok()
        .and_then(|i| F.get(i))
        .map_or(SprigStr::EMPTY, |s| name(s))
}

/// The UI Events name of GLFW key `key` (`GLFW_KEY_ESCAPE` gives `"Escape"`, `GLFW_KEY_A` gives `"a"`), or an
/// empty string. The keypad's keys name what they type with Num Lock on.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_key_name_glfw(key: i32) -> SprigStr {
    guard(SprigStr::EMPTY, || {
        Ok(match key {
            32..=96 => char_name(key as u8),
            256 => name("Escape\0"),
            257 | 335 => name("Enter\0"),
            258 => name("Tab\0"),
            259 => name("Backspace\0"),
            260 => name("Insert\0"),
            261 => name("Delete\0"),
            262 => name("ArrowRight\0"),
            263 => name("ArrowLeft\0"),
            264 => name("ArrowDown\0"),
            265 => name("ArrowUp\0"),
            266 => name("PageUp\0"),
            267 => name("PageDown\0"),
            268 => name("Home\0"),
            269 => name("End\0"),
            280 => name("CapsLock\0"),
            281 => name("ScrollLock\0"),
            282 => name("NumLock\0"),
            283 => name("PrintScreen\0"),
            284 => name("Pause\0"),
            290..=313 => f_key(key - 289),
            320..=329 => char_name(b'0' + (key - 320) as u8),
            330 => char_name(b'.'),
            331 => char_name(b'/'),
            332 => char_name(b'*'),
            333 => char_name(b'-'),
            334 => char_name(b'+'),
            336 => char_name(b'='),
            340 | 344 => name("Shift\0"),
            341 | 345 => name("Control\0"),
            342 | 346 => name("Alt\0"),
            343 | 347 => name("Meta\0"),
            348 => name("ContextMenu\0"),
            _ => SprigStr::EMPTY,
        })
    })
}

/// SDL's keycodes for keys that type no character: the key's scancode with this bit set, in SDL 2 and SDL 3.
const SDL_SCANCODE_MASK: u32 = 1 << 30;

/// The UI Events name of SDL keycode `key` (an `SDL_Keycode`, SDL 2's or SDL 3's: `SDLK_ESCAPE` gives
/// `"Escape"`, `SDLK_A` gives `"a"`), or an empty string. SDL's keycodes follow the layout, so the name does too.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_key_name_sdl(key: u32) -> SprigStr {
    guard(SprigStr::EMPTY, || {
        Ok(match key {
            8 => name("Backspace\0"),
            9 => name("Tab\0"),
            13 => name("Enter\0"),
            27 => name("Escape\0"),
            32..=126 => char_name(key as u8),
            127 => name("Delete\0"),
            k if k & SDL_SCANCODE_MASK != 0 => match k & !SDL_SCANCODE_MASK {
                57 => name("CapsLock\0"),
                s @ 58..=69 => f_key(s as i32 - 57),
                70 => name("PrintScreen\0"),
                71 => name("ScrollLock\0"),
                72 => name("Pause\0"),
                73 => name("Insert\0"),
                74 => name("Home\0"),
                75 => name("PageUp\0"),
                77 => name("End\0"),
                78 => name("PageDown\0"),
                79 => name("ArrowRight\0"),
                80 => name("ArrowLeft\0"),
                81 => name("ArrowDown\0"),
                82 => name("ArrowUp\0"),
                83 => name("NumLock\0"),
                84 => char_name(b'/'),
                85 => char_name(b'*'),
                86 => char_name(b'-'),
                87 => char_name(b'+'),
                88 => name("Enter\0"),
                s @ 89..=97 => char_name(b'1' + (s - 89) as u8),
                98 => char_name(b'0'),
                99 => char_name(b'.'),
                101 | 118 => name("ContextMenu\0"),
                103 => char_name(b'='),
                s @ 104..=115 => f_key(s as i32 - 91),
                224 | 228 => name("Control\0"),
                225 | 229 => name("Shift\0"),
                226 | 230 => name("Alt\0"),
                227 | 231 => name("Meta\0"),
                _ => SprigStr::EMPTY,
            },
            _ => SprigStr::EMPTY,
        })
    })
}

/// The UI Events name of Win32 virtual key `vk` (`VK_ESCAPE` gives `"Escape"`, `'A'` gives `"a"`), or an empty
/// string. The punctuation keys (`VK_OEM_1` and the rest) name what they type on a US layout.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_key_name_win32(vk: u32) -> SprigStr {
    guard(SprigStr::EMPTY, || {
        Ok(match vk {
            0x08 => name("Backspace\0"),
            0x09 => name("Tab\0"),
            0x0C => name("Clear\0"),
            0x0D => name("Enter\0"),
            0x10 | 0xA0 | 0xA1 => name("Shift\0"),
            0x11 | 0xA2 | 0xA3 => name("Control\0"),
            0x12 | 0xA4 | 0xA5 => name("Alt\0"),
            0x13 => name("Pause\0"),
            0x14 => name("CapsLock\0"),
            0x1B => name("Escape\0"),
            0x20 => char_name(b' '),
            0x21 => name("PageUp\0"),
            0x22 => name("PageDown\0"),
            0x23 => name("End\0"),
            0x24 => name("Home\0"),
            0x25 => name("ArrowLeft\0"),
            0x26 => name("ArrowUp\0"),
            0x27 => name("ArrowRight\0"),
            0x28 => name("ArrowDown\0"),
            0x2C => name("PrintScreen\0"),
            0x2D => name("Insert\0"),
            0x2E => name("Delete\0"),
            0x30..=0x39 | 0x41..=0x5A => char_name(vk as u8),
            0x5B | 0x5C => name("Meta\0"),
            0x5D => name("ContextMenu\0"),
            0x60..=0x69 => char_name(b'0' + (vk - 0x60) as u8),
            0x6A => char_name(b'*'),
            0x6B => char_name(b'+'),
            0x6D => char_name(b'-'),
            0x6E => char_name(b'.'),
            0x6F => char_name(b'/'),
            0x70..=0x87 => f_key(vk as i32 - 0x6F),
            0x90 => name("NumLock\0"),
            0x91 => name("ScrollLock\0"),
            0xBA => char_name(b';'),
            0xBB => char_name(b'='),
            0xBC => char_name(b','),
            0xBD => char_name(b'-'),
            0xBE => char_name(b'.'),
            0xBF => char_name(b'/'),
            0xC0 => char_name(b'`'),
            0xDB => char_name(b'['),
            0xDC => char_name(b'\\'),
            0xDD => char_name(b']'),
            0xDE => char_name(b'\''),
            _ => SprigStr::EMPTY,
        })
    })
}

/// The density of the screen native window `window` is mostly on, measured from the screen's report of its size
/// (its EDID), in CSS pixels an inch at the window's scale, with [`SPRIG_DENSITY_MEASURED`] in `source` if it isn't
/// null. On Windows `window` is an `HWND`. Where it can't be told (another system, a handle that names no window,
/// a screen that doesn't say its size) it gives 0 and [`SPRIG_DENSITY_UNKNOWN`]. Ask again when the window moves
/// to another screen or its scale changes, and pass what it gives to
/// [`sprig_document_set_screen_density`](crate::document::sprig_document_set_screen_density).
///
/// # Safety
///
/// `source` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_screen_density_for_window(window: *mut c_void, source: *mut u32) -> f32 {
    let screen = guard(None, || Ok(sprig_screen::of_native_window(window)));
    let (density, from) = match screen {
        Some(s) => (s.css_px_per_inch, SPRIG_DENSITY_MEASURED),
        None => (0.0, SPRIG_DENSITY_UNKNOWN),
    };
    // SAFETY: the caller promises `source` is null or writable.
    unsafe { put(source, from) };
    density
}
