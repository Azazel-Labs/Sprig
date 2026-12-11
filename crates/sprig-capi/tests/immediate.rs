//! C callers can combine retained markup and immediate UI without rebuilding or losing input.
#![allow(unsafe_code)]

use sprig_capi::{
    document::*, ffi::*, immediate::*, immediate_layout::*, immediate_widgets::*, input::*, markup::*, strings::*,
    tree::*,
};
use std::ffi::{CStr, c_void};
use std::ptr;

fn s(s: &CStr) -> SprigStr {
    SprigStr {
        ptr: s.as_ptr(),
        len: SPRIG_NUL,
    }
}
fn text(s: SprigStr) -> String {
    if s.ptr.is_null() {
        return String::new();
    }
    // SAFETY: copies a freshly returned view before its owner is used again.
    String::from_utf8(unsafe { std::slice::from_raw_parts(s.ptr.cast(), s.len) }.to_vec()).unwrap()
}

struct State {
    button: SprigNode,
    label: SprigNode,
    clicks: usize,
    checked: bool,
    text: *mut SprigString,
    hide: bool,
    error: bool,
}

unsafe extern "C" fn body(ui: *mut SprigUi, data: *mut c_void) {
    // SAFETY: the test passes a live State and the builder is scoped to this callback.
    unsafe {
        let state = &mut *data.cast::<State>();
        state.label = sprig_ui_text(ui, s(c"Immediate label")).node;
        if !state.hide {
            let r = sprig_ui_button(ui, s(c"Click###button"));
            state.button = r.node;
            state.clicks += usize::from(r.clicked);
        }
        sprig_ui_checkbox(ui, s(c"Enabled"), &mut state.checked);
        sprig_ui_input_text(ui, s(c"Name"), state.text);
        if state.error {
            sprig_ui_progress(ui, f32::NAN);
        }
    }
}

unsafe extern "C" fn build(ui: *mut SprigUi, data: *mut c_void) {
    // SAFETY: the frame callback lends its builder to the synchronous nested callback.
    unsafe {
        sprig_ui_group(ui, Some(body), data);
    }
}

#[test]
fn markup_and_immediate_mode_share_input_and_incremental_rendering() {
    // SAFETY: all handles live until the frees below; strings and output/value pointers are valid.
    unsafe {
        let doc=sprig_document_from_html(c"<body><p id=\"retained\" data-empty=\"\">Retained <b>markup</b></p><input id=\"field\" value=\"before\"><div id=\"im\"></div></body>".as_ptr(),SPRIG_NUL);
        let root = sprig_document_element(doc, c"im".as_ptr(), SPRIG_NUL);
        let retained = sprig_document_element(doc, c"retained".as_ptr(), SPRIG_NUL);
        let im = sprig_im_new(doc, root);
        assert!(!im.is_null());
        let mut state = State {
            button: 0,
            label: 0,
            clicks: 0,
            checked: false,
            text: sprig_string_new(c"one".as_ptr(), SPRIG_NUL),
            hide: false,
            error: false,
        };
        let data = (&mut state as *mut State).cast();
        assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_OK);
        assert_ne!(sprig_document_update(doc, 600, 500, 1.0), SPRIG_DAMAGE_ERROR);
        let button = state.button;
        let label = state.label;
        assert_eq!(text(sprig_document_text_content(doc, retained)), "Retained markup");
        let empty = sprig_document_attr(doc, retained, c"data-empty".as_ptr(), SPRIG_NUL);
        assert!(!empty.ptr.is_null());
        assert_eq!(empty.len, 0);
        assert!(
            sprig_document_attr(doc, retained, c"missing".as_ptr(), SPRIG_NUL)
                .ptr
                .is_null()
        );
        let field = sprig_document_element(doc, c"field".as_ptr(), SPRIG_NUL);
        assert!(sprig_document_set_value(doc, field, c"after".as_ptr(), SPRIG_NUL));
        assert_eq!(text(sprig_document_value(doc, field)), "after");
        assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_OK);
        sprig_document_update(doc, 600, 500, 1.0);
        assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_OK);
        assert_eq!(sprig_document_update(doc, 600, 500, 1.0), SPRIG_DAMAGE_NONE);
        assert_eq!((state.button, state.label), (button, label));
        let mut rect = SprigRect::default();
        assert_eq!(sprig_document_element_rect(doc, button, &mut rect), SPRIG_OK);
        sprig_document_pointer_down(
            doc,
            rect.x + rect.width / 2.0,
            rect.y + rect.height / 2.0,
            SPRIG_BUTTON_PRIMARY,
        );
        sprig_document_pointer_up(
            doc,
            rect.x + rect.width / 2.0,
            rect.y + rect.height / 2.0,
            SPRIG_BUTTON_PRIMARY,
        );
        assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_OK);
        assert_eq!(state.clicks, 1);
        sprig_document_update(doc, 600, 500, 1.0);
        assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_OK);
        assert_eq!(state.clicks, 1, "input is consumed once");
        state.hide = true;
        assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_OK);
        assert_eq!(sprig_document_parent(doc, button), SPRIG_NO_NODE);
        assert_eq!(sprig_last_status(), SPRIG_ERROR_RANGE);
        assert_eq!(sprig_document_element(doc, c"retained".as_ptr(), SPRIG_NUL), retained);
        assert!(text(sprig_im_problems(im)).is_empty());
        sprig_string_free(state.text);
        sprig_im_free(im);
        sprig_document_free(doc);
    }
}

#[test]
fn frame_errors_wrong_documents_and_stale_roots_are_reported() {
    // SAFETY: all handles and strings remain live for their calls; no callback retains its builder.
    unsafe {
        let doc = sprig_document_from_html(c"<body><div id=\"im\"></div></body>".as_ptr(), SPRIG_NUL);
        let other = sprig_document_from_html(c"<body></body>".as_ptr(), SPRIG_NUL);
        let root = sprig_document_element(doc, c"im".as_ptr(), SPRIG_NUL);
        let im = sprig_im_new(doc, root);
        let mut state = State {
            button: 0,
            label: 0,
            clicks: 0,
            checked: false,
            text: sprig_string_new(ptr::null(), 0),
            hide: false,
            error: true,
        };
        let data = (&mut state as *mut State).cast();
        assert_eq!(
            sprig_im_frame(ptr::null_mut(), doc, Some(build), data),
            SPRIG_ERROR_NULL
        );
        assert_eq!(sprig_im_frame(im, other, Some(build), data), SPRIG_ERROR_STATE);
        assert_eq!(sprig_im_frame(im, doc, None, data), SPRIG_ERROR_NULL);
        assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_ERROR_RANGE);
        assert!(text(sprig_last_error()).contains("finite"));
        state.error = false;
        assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_OK);
        assert_eq!(sprig_document_remove(doc, root), SPRIG_OK);
        assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_ERROR_STATE);
        sprig_string_free(state.text);
        sprig_im_free(im);
        sprig_document_free(doc);
        sprig_document_free(other);
    }
}

#[test]
fn growable_strings_preserve_unicode_and_reject_invalid_utf8() {
    // SAFETY: buffers have their declared lengths and the string is used until freed.
    unsafe {
        let value = "漢字🙂".repeat(8192);
        let owned = sprig_string_new(value.as_ptr().cast(), value.len());
        assert_eq!(text(sprig_string_get(owned)), value);
        assert_eq!(sprig_string_set(owned, [0xffu8].as_ptr().cast(), 1), SPRIG_ERROR_UTF8);
        assert_eq!(text(sprig_string_get(owned)), value);
        sprig_string_free(owned);
    }
}

#[test]
fn markup_scrolling_and_hit_tests_use_target_pixels() {
    // SAFETY: the document, strings and writable outputs stay live throughout each call.
    unsafe {
        let doc = sprig_document_from_html(
            c"<body style=\"margin:0\"><div id=\"scroll\" style=\"width:100px;height:50px;overflow:scroll\"><div id=\"child\" style=\"width:80px;height:200px\">Before <b>inside</b> after</div></div></body>".as_ptr(),
            SPRIG_NUL,
        );
        assert!(!doc.is_null());
        assert_eq!(sprig_document_set_theme(doc, c"editor".as_ptr(), SPRIG_NUL), SPRIG_OK);
        let scroll = sprig_document_element(doc, c"scroll".as_ptr(), SPRIG_NUL);
        let child = sprig_document_element(doc, c"child".as_ptr(), SPRIG_NUL);
        assert_ne!(sprig_document_update(doc, 400, 400, 2.0), SPRIG_DAMAGE_ERROR);
        assert_eq!(text(sprig_document_text_content(doc, child)), "Before inside after");
        assert!(sprig_document_scroll_to(doc, scroll, 0.0, 60.0));
        assert_ne!(sprig_document_update(doc, 400, 400, 2.0), SPRIG_DAMAGE_ERROR);
        let (mut x, mut y) = (-1.0, -1.0);
        assert_eq!(sprig_document_scroll_offset(doc, scroll, &mut x, &mut y), SPRIG_OK);
        assert_eq!((x, y), (0.0, 60.0));
        assert_eq!(sprig_document_hit_test(doc, 40.0, 40.0), child);
        assert!(!sprig_document_scroll_to(doc, scroll, 0.0, 60.0));
        assert!(!sprig_document_scroll_to(doc, scroll, 0.0, f32::NAN));
        assert_eq!(sprig_last_status(), SPRIG_ERROR_RANGE);
        sprig_document_free(doc);
    }
}
