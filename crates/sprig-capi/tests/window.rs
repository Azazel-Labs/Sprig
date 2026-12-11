//! The C API's help for a host's window (key names, wheel lines, the screen's density) and the canvas place's
//! target, called as a C program calls them.

#![allow(unsafe_code)]

use sprig_capi::density::*;
use sprig_capi::document::*;
use sprig_capi::ffi::*;
use sprig_capi::input::*;
use sprig_capi::records::*;
use sprig_capi::render::*;
use sprig_capi::window::*;

/// The bytes of a string Sprig returned, checking the NUL byte after them.
fn text(s: SprigStr) -> String {
    if s.ptr.is_null() {
        assert_eq!(s.len, 0);
        return String::new();
    }
    // SAFETY: Sprig returns `len` readable bytes at `ptr` and a NUL byte after them, valid while the library is
    // loaded.
    let bytes = unsafe { std::slice::from_raw_parts(s.ptr.cast::<u8>(), s.len + 1) };
    assert_eq!(bytes[s.len], 0, "a NUL byte follows");
    String::from_utf8(bytes[..s.len].to_vec()).expect("UTF-8")
}

/// A document made from `html`, updated once at 400 by 240 pixels, scale 1.
fn page(html: &str) -> *mut SprigDocument {
    // SAFETY: the HTML is `len` readable bytes.
    let doc = unsafe { sprig_document_from_html(html.as_ptr().cast(), html.len()) };
    assert!(!doc.is_null(), "{}", text(sprig_last_error()));
    // SAFETY: `doc` is live.
    assert_eq!(unsafe { sprig_document_update(doc, 400, 240, 1.0) }, SPRIG_DAMAGE_FULL);
    doc
}

#[test]
fn keys_have_their_ui_events_names() {
    let glfw = |k| text(sprig_key_name_glfw(k));
    assert_eq!(glfw(256), "Escape");
    assert_eq!(glfw(257), "Enter");
    assert_eq!(glfw(335), "Enter");
    assert_eq!(glfw(65), "a");
    assert_eq!(glfw(90), "z");
    assert_eq!(glfw(48), "0");
    assert_eq!(glfw(32), " ");
    assert_eq!(glfw(59), ";");
    assert_eq!(glfw(263), "ArrowLeft");
    assert_eq!(glfw(290), "F1");
    assert_eq!(glfw(313), "F24");
    assert_eq!(glfw(314), "");
    assert_eq!(glfw(325), "5");
    assert_eq!(glfw(341), "Control");
    assert_eq!(glfw(-1), "");

    let sdl = |k| text(sprig_key_name_sdl(k));
    const MASK: u32 = 1 << 30;
    assert_eq!(sdl(27), "Escape");
    assert_eq!(sdl(13), "Enter");
    assert_eq!(sdl(u32::from(b'a')), "a");
    assert_eq!(sdl(u32::from(b'A')), "a");
    assert_eq!(sdl(127), "Delete");
    assert_eq!(sdl(MASK | 80), "ArrowLeft");
    assert_eq!(sdl(MASK | 58), "F1");
    assert_eq!(sdl(MASK | 69), "F12");
    assert_eq!(sdl(MASK | 104), "F13");
    assert_eq!(sdl(MASK | 89), "1");
    assert_eq!(sdl(MASK | 98), "0");
    assert_eq!(sdl(MASK | 224), "Control");
    assert_eq!(sdl(MASK | 999), "");
    assert_eq!(sdl(0x1F600), "");

    let win32 = |k| text(sprig_key_name_win32(k));
    assert_eq!(win32(0x1B), "Escape");
    assert_eq!(win32(0x41), "a");
    assert_eq!(win32(0x31), "1");
    assert_eq!(win32(0x25), "ArrowLeft");
    assert_eq!(win32(0x70), "F1");
    assert_eq!(win32(0x87), "F24");
    assert_eq!(win32(0x61), "1");
    assert_eq!(win32(0xBA), ";");
    assert_eq!(win32(0xDE), "'");
    assert_eq!(win32(0xA3), "Control");
    assert_eq!(win32(0xFF), "");
}

#[test]
fn a_wheel_line_scrolls_as_far_as_a_browser_notch() {
    const TALL: &str = r#"<!doctype html><html><head><style>
body { margin: 0; }
#list { width: 300px; height: 200px; overflow: auto; }
#mark { margin-top: 300px; height: 20px; background: #345; }
#rest { height: 2000px; }
</style></head><body><div id="list"><div id="mark"></div><div id="rest"></div></div></body></html>"#;
    let top = |doc| {
        let mut r = SprigRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
        // SAFETY: `doc` is live and `r` writable.
        unsafe {
            let node = sprig_document_element(doc, c"mark".as_ptr(), SPRIG_NUL);
            assert_eq!(sprig_document_element_rect(doc, node, &mut r), SPRIG_OK);
        }
        r.y
    };
    let (lines, pixels) = (page(TALL), page(TALL));
    // SAFETY: the documents are live until freed.
    unsafe {
        let before = top(lines);
        sprig_document_pointer_move(lines, 100.0, 100.0);
        sprig_document_pointer_move(pixels, 100.0, 100.0);
        assert!(sprig_document_wheel_lines(lines, 0.0, 2.0).taken);
        assert!(sprig_document_wheel(pixels, 0.0, 2.0 * SPRIG_WHEEL_LINE).taken);
        sprig_document_update(lines, 400, 240, 1.0);
        sprig_document_update(pixels, 400, 240, 1.0);
        assert_eq!(top(lines), top(pixels));
        assert_eq!(before - top(lines), 2.0 * SPRIG_WHEEL_LINE);
        sprig_document_free(lines);
        sprig_document_free(pixels);
    }
}

#[test]
fn a_window_that_isnt_one_has_no_density() {
    let mut source = SPRIG_DENSITY_MEASURED;
    // SAFETY: `source` is writable, and a null window names none.
    let density = unsafe { sprig_screen_density_for_window(std::ptr::null_mut(), &mut source) };
    assert_eq!((density, source), (0.0, SPRIG_DENSITY_UNKNOWN));
    // SAFETY: a null `source` is allowed.
    let density = unsafe { sprig_screen_density_for_window(std::ptr::null_mut(), std::ptr::null_mut()) };
    assert_eq!(density, 0.0);
}

#[test]
fn a_canvas_place_names_its_target() {
    const CANVASES: &str = r#"<!doctype html><html><head><style>
body { margin: 0; background: #222; }
canvas { position: absolute; width: 80px; height: 60px; }
#flat { left: 10px; top: 10px; }
#round { left: 120px; top: 10px; border-radius: 12px; }
</style></head><body><canvas id="flat"></canvas><canvas id="round"></canvas></body></html>"#;
    let doc = page(CANVASES);
    // SAFETY: the handles are live until freed.
    unsafe {
        let core = sprig_core_new(4096);
        assert_eq!(sprig_core_update(core, doc), SPRIG_OK);
        let mut targets = Vec::new();
        for p in 0..sprig_core_pass_count(core) {
            let mut pass = std::mem::zeroed::<SprigPass>();
            assert_eq!(sprig_core_pass(core, p, &mut pass), SPRIG_OK);
            let mut count = 0;
            let items = sprig_core_pass_items(core, p, &mut count);
            for i in 0..count {
                let item = *items.add(i);
                if item.kind != SPRIG_ITEM_HOST {
                    continue;
                }
                let mut place = std::mem::zeroed::<SprigHostPlace>();
                assert_eq!(sprig_core_host_place(core, p, item.index, &mut place), SPRIG_OK);
                assert_eq!(place.visible, 1);
                assert_eq!(place.target, pass.target, "the canvas draws in its pass's target");
                targets.push(place.target);
            }
        }
        targets.sort();
        assert_eq!(targets.len(), 2, "both canvases are drawn");
        assert_eq!(targets[0], 0, "the square canvas draws in the backend's own target");
        assert!(targets[1] > 0, "the rounded canvas draws in a texture of its own");
        sprig_core_free(core);
        sprig_document_free(doc);
    }
}
