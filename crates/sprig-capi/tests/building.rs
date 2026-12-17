//! The C API's tree building, event log, fonts and typing, called as a C program calls them.

#![allow(unsafe_code)]

use sprig_capi::controls::*;
use sprig_capi::document::*;
use sprig_capi::events::*;
use sprig_capi::ffi::*;
use sprig_capi::input::*;
use sprig_capi::input_hints::*;
use sprig_capi::text::*;
use sprig_capi::tree::*;

/// The bytes of a string Sprig returned.
fn text(s: SprigStr) -> String {
    if s.ptr.is_null() {
        return String::new();
    }
    // SAFETY: Sprig returns `len` readable bytes at `ptr`, valid until the next call on the document, and this
    // copies them at once.
    let bytes = unsafe { std::slice::from_raw_parts(s.ptr.cast::<u8>(), s.len) };
    String::from_utf8(bytes.to_vec()).expect("UTF-8")
}

/// A document made from `html`, updated once at 400 by 240 pixels at `scale`.
fn page(html: &str, scale: f32) -> *mut SprigDocument {
    // SAFETY: the HTML is `len` readable bytes.
    let doc = unsafe { sprig_document_from_html(html.as_ptr().cast(), html.len()) };
    assert!(!doc.is_null(), "{}", text(sprig_last_error()));
    // SAFETY: `doc` is live.
    let damage = unsafe { sprig_document_update(doc, 400, 240, scale) };
    assert_eq!(damage, SPRIG_DAMAGE_FULL);
    doc
}

fn attr(name: &std::ffi::CStr, value: &std::ffi::CStr) -> SprigAttr {
    SprigAttr {
        name: name.as_ptr(),
        name_len: SPRIG_NUL,
        value: value.as_ptr(),
        value_len: SPRIG_NUL,
    }
}

/// The tags of `node`'s children, `#text` for text.
fn children(doc: *mut SprigDocument, node: SprigNode) -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: `doc` is live.
    unsafe {
        let mut c = sprig_document_first_child(doc, node);
        while c != SPRIG_NO_NODE {
            assert_eq!(sprig_document_parent(doc, c), node);
            let tag = text(sprig_document_tag(doc, c));
            out.push(if tag.is_empty() { "#text".into() } else { tag });
            c = sprig_document_next_sibling(doc, c);
        }
    }
    out
}

#[test]
fn a_page_is_built_moved_and_taken_apart_without_markup() {
    let doc = page("<body style=\"margin: 0\"></body>", 1.0);
    // SAFETY: `doc` is live until freed; strings are NUL-terminated or as long as their lengths say; arrays are as
    // long as their counts.
    unsafe {
        let body = sprig_document_body(doc);
        assert_ne!(body, SPRIG_NO_NODE);
        assert_eq!(text(sprig_document_tag(doc, body)), "body");

        let attrs = [
            attr(c"id", c"box"),
            attr(c"style", c"width: 50px; height: 20px; background: red"),
        ];
        let boxed =
            sprig_document_create_element(doc, body, SPRIG_NO_NODE, c"DIV".as_ptr(), SPRIG_NUL, attrs.as_ptr(), 2);
        assert_ne!(boxed, SPRIG_NO_NODE, "{}", text(sprig_last_error()));
        assert_eq!(sprig_document_element(doc, c"box".as_ptr(), SPRIG_NUL), boxed);
        let hi = sprig_document_create_text(doc, boxed, SPRIG_NO_NODE, c"hi".as_ptr(), SPRIG_NUL);
        assert_ne!(hi, SPRIG_NO_NODE);
        let header = sprig_document_create_element(doc, body, boxed, c"h1".as_ptr(), SPRIG_NUL, std::ptr::null(), 0);
        assert_eq!(children(doc, body), ["h1", "div"]);
        assert_eq!(children(doc, boxed), ["#text"]);

        let mut made = [SPRIG_NO_NODE; 1];
        let mut count = 0;
        let html = "<p>one</p><p>two</p>";
        let status = sprig_document_insert_html(
            doc,
            body,
            SPRIG_NO_NODE,
            html.as_ptr().cast(),
            html.len(),
            made.as_mut_ptr(),
            made.len(),
            &mut count,
        );
        assert_eq!(status, SPRIG_OK);
        assert_eq!(count, 2, "both counted, one written");
        assert_eq!(text(sprig_document_tag(doc, made[0])), "p");
        assert_eq!(children(doc, body), ["h1", "div", "p", "p"]);

        assert_eq!(sprig_document_move(doc, made[0], body, header), SPRIG_OK);
        assert_eq!(children(doc, body), ["p", "h1", "div", "p"]);
        assert_eq!(sprig_document_move(doc, body, boxed, SPRIG_NO_NODE), SPRIG_ERROR_STATE);
        assert_eq!(sprig_document_move(doc, made[0], hi, SPRIG_NO_NODE), SPRIG_ERROR_STATE);
        assert_eq!(
            sprig_document_move(doc, made[0], body, hi),
            SPRIG_ERROR_STATE,
            "not a child of body"
        );

        let copy = sprig_document_insert_clone(doc, boxed, body, SPRIG_NO_NODE);
        assert_ne!(copy, SPRIG_NO_NODE);
        assert_eq!(children(doc, copy), ["#text"]);

        let template = sprig_document_template(doc, c"<li class=\"row\">row</li>".as_ptr(), SPRIG_NUL);
        assert_ne!(template, SPRIG_NO_TEMPLATE, "{}", text(sprig_last_error()));
        let list =
            sprig_document_create_element(doc, body, SPRIG_NO_NODE, c"ul".as_ptr(), SPRIG_NUL, std::ptr::null(), 0);
        for _ in 0..3 {
            assert_ne!(
                sprig_document_insert_template(doc, template, list, SPRIG_NO_NODE),
                SPRIG_NO_NODE
            );
        }
        assert_eq!(children(doc, list), ["li", "li", "li"]);
        assert_eq!(sprig_document_drop_template(doc, template), SPRIG_OK);
        assert_eq!(
            sprig_document_insert_template(doc, template, list, SPRIG_NO_NODE),
            SPRIG_NO_NODE
        );
        assert_eq!(sprig_last_status(), SPRIG_ERROR_RANGE);
        assert_eq!(children(doc, list).len(), 3, "copies stay");
        assert_eq!(
            sprig_document_template(doc, c"<b></b><i></i>".as_ptr(), SPRIG_NUL),
            SPRIG_NO_TEMPLATE
        );
        assert_eq!(sprig_last_status(), SPRIG_ERROR_STATE);

        assert_ne!(sprig_document_update(doc, 400, 240, 1.0), SPRIG_DAMAGE_NONE);
        let mut r = SprigRect::default();
        assert_eq!(sprig_document_element_rect(doc, boxed, &mut r), SPRIG_OK);
        assert_eq!((r.width, r.height), (50.0, 20.0));

        // A removed node's handle, and its subtree's, name nothing, even once their places are reused.
        assert_eq!(sprig_document_remove(doc, boxed), SPRIG_OK);
        assert_eq!(sprig_document_tag(doc, boxed).len, 0);
        assert_eq!(sprig_last_status(), SPRIG_ERROR_RANGE);
        assert_eq!(
            sprig_document_set_text(doc, hi, c"x".as_ptr(), SPRIG_NUL),
            SPRIG_ERROR_RANGE
        );
        assert_eq!(sprig_document_remove(doc, boxed), SPRIG_ERROR_RANGE);
        let again = sprig_document_create_element(
            doc,
            body,
            SPRIG_NO_NODE,
            c"div".as_ptr(),
            SPRIG_NUL,
            std::ptr::null(),
            0,
        );
        assert_ne!(again, boxed);
        assert_eq!(sprig_document_parent(doc, boxed), SPRIG_NO_NODE);
        assert_eq!(sprig_document_parent(doc, again), body);
        assert_eq!(
            sprig_document_create_text(doc, hi, SPRIG_NO_NODE, c"x".as_ptr(), SPRIG_NUL),
            SPRIG_NO_NODE
        );
        assert_eq!(sprig_last_status(), SPRIG_ERROR_RANGE);
        assert_ne!(sprig_document_update(doc, 400, 240, 1.0), SPRIG_DAMAGE_NONE);
        sprig_document_free(doc);
    }
}

#[test]
fn the_event_log_reads_what_input_did() {
    let html = r#"<body style="margin: 0">
<button id="go" style="position: absolute; left: 10px; top: 10px; width: 80px; height: 30px">Go</button>
<div id="spin" style="animation: spin 1s 2"></div>
<style>@keyframes spin { to { opacity: 0.5 } }</style>
</body>"#;
    let doc = page(html, 2.0);
    // SAFETY: `doc` is live until freed; strings are NUL-terminated; `out` records are writable.
    unsafe {
        let go = sprig_document_element(doc, c"go".as_ptr(), SPRIG_NUL);
        sprig_document_pointer_down(doc, 100.0, 50.0, SPRIG_BUTTON_PRIMARY);
        assert_eq!(sprig_document_event_count(doc), 0, "off until turned on");
        assert_eq!(sprig_document_set_event_log(doc, true), SPRIG_OK);
        sprig_document_set_time(doc, 0.0);
        sprig_document_update(doc, 400, 240, 2.0);
        sprig_document_pointer_up(doc, 100.0, 50.0, SPRIG_BUTTON_PRIMARY);
        sprig_document_pointer_down(doc, 100.0, 50.0, SPRIG_BUTTON_PRIMARY);
        let mut events = Vec::new();
        for i in 0..sprig_document_event_count(doc) {
            let mut e = SprigEvent::default();
            assert!(sprig_document_event(doc, i, &mut e));
            events.push(e);
        }
        assert!(!sprig_document_event(doc, events.len(), &mut SprigEvent::default()));
        let press = events.iter().find(|e| e.kind == SPRIG_EVENT_PRESS).expect("a press");
        assert_eq!(
            (press.x, press.y, press.user),
            (100.0, 50.0, 1),
            "target pixels, user 1"
        );
        let (mut across, mut down) = (-1.0, -1.0);
        assert_eq!(
            sprig_document_fraction_in(doc, go, press.x, press.y, &mut across, &mut down),
            SPRIG_OK
        );
        assert_eq!((across, down), (0.5, 0.5), "the middle of the button");
        assert_eq!(
            sprig_document_fraction_in(doc, go, 0.0, 400.0, &mut across, &mut down),
            SPRIG_OK
        );
        assert_eq!((across, down), (0.0, 1.0), "held to the box");
        assert!(
            events.iter().any(|e| e.kind == SPRIG_EVENT_ACTIVATED && e.node == go),
            "{events:?}"
        );
        assert!(events.iter().any(|e| e.kind == SPRIG_EVENT_RELEASE));

        sprig_document_update(doc, 400, 240, 2.0);
        assert_eq!(
            sprig_document_event_count(doc),
            0,
            "each update starts the next frame's list"
        );
        sprig_document_set_time(doc, 1.5);
        sprig_document_update(doc, 400, 240, 2.0);
        let spin = sprig_document_element(doc, c"spin".as_ptr(), SPRIG_NUL);
        let mut kinds = Vec::new();
        for i in 0..sprig_document_animation_event_count(doc) {
            let mut e = std::mem::zeroed::<SprigAnimationEvent>();
            assert!(sprig_document_animation_event(doc, i, &mut e));
            assert_eq!(e.node, spin);
            assert_eq!(e.pseudo, SPRIG_PSEUDO_NONE);
            let name = std::slice::from_raw_parts(e.name.cast::<u8>(), e.name_len);
            assert_eq!(name, b"spin");
            assert_eq!(*e.name.add(e.name_len), 0, "NUL-terminated");
            kinds.push(e.kind);
        }
        assert!(kinds.contains(&SPRIG_ANIMATION_ITERATION), "{kinds:?}");
        sprig_document_free(doc);
    }
}

#[test]
fn fonts_typing_and_the_cursor() {
    let html = r#"<body style="margin: 0; font-family: Mine">
<input id="name" style="position: absolute; left: 10px; top: 10px; width: 150px; height: 24px">
<input id="secret" type="password" style="position: absolute; left: 10px; top: 50px; width: 150px; height: 24px">
<a href="x" id="link" style="position: absolute; left: 10px; top: 100px">link</a>
</body>"#;
    let doc = page(html, 2.0);
    let font = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../sprig-text/fonts/InterVariable.ttf"
    ))
    .expect("font");
    // SAFETY: `doc` is live until freed; strings are NUL-terminated or as long as their lengths say; `out` records
    // are writable.
    unsafe {
        assert_eq!(
            sprig_document_add_font(
                doc,
                c"Mine".as_ptr(),
                SPRIG_NUL,
                font.as_ptr(),
                font.len(),
                100,
                900,
                false
            ),
            SPRIG_OK
        );
        let junk = [1u8, 2, 3, 4];
        assert_eq!(
            sprig_document_add_font(
                doc,
                c"Junk".as_ptr(),
                SPRIG_NUL,
                junk.as_ptr(),
                junk.len(),
                400,
                0,
                false
            ),
            SPRIG_ERROR_FORMAT
        );
        assert_eq!(sprig_document_set_system_fonts(doc, false), SPRIG_OK);
        sprig_document_update(doc, 400, 240, 2.0);

        assert!(
            !sprig_document_text_input(doc, &mut SprigTextInput::default()),
            "nothing being edited"
        );
        assert_eq!(text(sprig_document_cursor(doc)), "default");
        sprig_document_pointer_move(doc, 60.0, 40.0);
        assert_eq!(text(sprig_document_cursor(doc)), "text");
        sprig_document_pointer_down(doc, 60.0, 40.0, SPRIG_BUTTON_PRIMARY);
        sprig_document_pointer_up(doc, 60.0, 40.0, SPRIG_BUTTON_PRIMARY);
        sprig_document_update(doc, 400, 240, 2.0);

        let name = sprig_document_element(doc, c"name".as_ptr(), SPRIG_NUL);
        let mut input = SprigTextInput::default();
        assert!(sprig_document_text_input(doc, &mut input));
        assert_eq!(input.field, name);
        assert_eq!(
            input.hints,
            SprigInputHints {
                mode: SPRIG_INPUT_MODE_TEXT,
                enter: SPRIG_ENTER_KEY_DEFAULT,
                capitalize: SPRIG_CAPITALIZE_DEFAULT,
                autocorrect: true,
                multiline: false,
                secret: false,
            }
        );
        let mut hints = SprigInputHints::default();
        assert!(sprig_document_input_hints(doc, 1, &mut hints));
        assert_eq!(hints, input.hints, "the same, for any user");
        assert!(!sprig_document_input_hints(doc, 2, &mut hints), "user 2 edits nothing");
        assert!(!sprig_document_input_hints(doc, 9, &mut hints), "no user 9");

        // Hints set without markup are attributes, read back the same; numbers past the last fail.
        let pin = SprigInputHints {
            mode: SPRIG_INPUT_MODE_NUMERIC,
            enter: SPRIG_ENTER_KEY_NEXT,
            capitalize: SPRIG_CAPITALIZE_NONE,
            autocorrect: false,
            multiline: false,
            secret: true,
        };
        let secret = sprig_document_element(doc, c"secret".as_ptr(), SPRIG_NUL);
        assert_eq!(sprig_document_set_input_hints(doc, secret, &pin), SPRIG_OK);
        assert!(sprig_document_input_hints_of(doc, secret, &mut hints));
        assert_eq!(hints, pin);
        let bad = SprigInputHints { mode: 99, ..pin };
        assert_eq!(sprig_document_set_input_hints(doc, secret, &bad), SPRIG_ERROR_RANGE);
        let link = sprig_document_element(doc, c"link".as_ptr(), SPRIG_NUL);
        assert!(
            !sprig_document_input_hints_of(doc, link, &mut hints),
            "a link isn't a text field"
        );
        assert_eq!(sprig_document_set_input_hints(doc, link, &pin), SPRIG_ERROR_RANGE);
        sprig_document_set_input_hints(
            doc,
            secret,
            &SprigInputHints {
                secret: true,
                mode: SPRIG_INPUT_MODE_TEXT,
                ..Default::default()
            },
        );
        assert_eq!((input.rect.x, input.rect.y), (20.0, 20.0), "target pixels");
        assert!(input.caret.height > 0.0);

        let composing = sprig_document_compose(doc, c"ni".as_ptr(), SPRIG_NUL, SPRIG_NUL, 0);
        assert!(composing.taken);
        assert_eq!(
            text(sprig_document_value(doc, name)),
            "",
            "a composition isn't typed yet"
        );
        sprig_document_compose(doc, c"".as_ptr(), 0, SPRIG_NUL, 0);
        sprig_document_text(doc, c"\u{4f60}".as_ptr(), SPRIG_NUL);
        assert_eq!(text(sprig_document_value(doc, name)), "\u{4f60}");

        let committed = sprig_document_commit_text(doc, c"from the prompt".as_ptr(), SPRIG_NUL, false);
        assert_eq!((committed.outcome, committed.node), (SPRIG_OUTCOME_EDITED, name));
        assert_eq!(text(sprig_document_value(doc, name)), "from the prompt");
        let submitted = sprig_document_commit_text(doc, c"done".as_ptr(), SPRIG_NUL, true);
        assert_eq!(submitted.outcome, SPRIG_OUTCOME_SUBMITTED);

        sprig_document_pointer_down(doc, 60.0, 120.0, SPRIG_BUTTON_PRIMARY);
        sprig_document_pointer_up(doc, 60.0, 120.0, SPRIG_BUTTON_PRIMARY);
        sprig_document_update(doc, 400, 240, 2.0);
        assert!(sprig_document_text_input(doc, &mut input));
        assert!(input.hints.secret && !input.hints.autocorrect);
        sprig_document_free(doc);
    }
}

#[test]
fn generated_animation_events_name_the_owner_and_pseudo_element() {
    let html = r#"<style>
        @keyframes pulse { to { opacity: 0.2 } }
        #p::before, #p::after { content: "X"; animation: pulse 1s linear infinite }
    </style><div id="p"></div>"#;
    // SAFETY: the input and output buffers live through each call; the document is freed once below.
    unsafe {
        let doc = sprig_document_from_html(html.as_ptr().cast(), html.len());
        assert!(!doc.is_null());
        assert_eq!(sprig_document_set_event_log(doc, true), SPRIG_OK);
        sprig_document_update(doc, 100, 80, 1.0);
        let owner = sprig_document_element(doc, c"p".as_ptr(), SPRIG_NUL);
        assert_eq!(sprig_document_animation_event_count(doc), 2);
        let mut pseudos = Vec::new();
        for i in 0..2 {
            let mut event = std::mem::zeroed::<SprigAnimationEvent>();
            assert!(sprig_document_animation_event(doc, i, &mut event));
            assert_eq!(event.node, owner);
            assert_eq!(event.kind, SPRIG_ANIMATION_START);
            pseudos.push(event.pseudo);
        }
        pseudos.sort_unstable();
        assert_eq!(pseudos, [SPRIG_PSEUDO_BEFORE, SPRIG_PSEUDO_AFTER]);
        sprig_document_free(doc);
    }
}

#[test]
fn checkboxes_radio_buttons_and_sliders() {
    let doc = page(
        r#"<body style="margin: 0"><input id="c" type="checkbox" style="margin: 0; width: 20px; height: 20px">
        <input id="r" type="radio" checked><input id="s" type="range" value="30"><input id="t"></body>"#,
        1.0,
    );
    // SAFETY: `doc` is live, and the strings are nul-terminated.
    unsafe {
        let [c, r, s, t] = [c"c", c"r", c"s", c"t"].map(|id| sprig_document_element(doc, id.as_ptr(), SPRIG_NUL));
        assert_eq!(sprig_document_checked(doc, c), 0);
        assert_eq!(sprig_document_checked(doc, r), 1);
        assert_eq!(sprig_document_checked(doc, s), -1, "a slider isn't checked or not");
        assert_eq!(sprig_document_checked(doc, t), -1);
        assert_eq!(text(sprig_document_value(doc, s)), "30");
        assert_eq!(text(sprig_document_value(doc, c)), "on");

        sprig_document_pointer_move(doc, 10.0, 10.0);
        sprig_document_pointer_down(doc, 10.0, 10.0, SPRIG_BUTTON_PRIMARY);
        let clicked = sprig_document_pointer_up(doc, 10.0, 10.0, SPRIG_BUTTON_PRIMARY);
        assert_eq!((clicked.outcome, clicked.node), (SPRIG_OUTCOME_EDITED, c));
        assert_eq!(sprig_document_checked(doc, c), 1);
        assert!(sprig_document_set_checked(doc, c, false));
        assert!(!sprig_document_set_checked(doc, c, false));
        assert!(!sprig_document_set_checked(doc, s, true));
        assert_eq!(sprig_document_checked(doc, c), 0);
        sprig_document_free(doc);
    }
}

#[test]
fn selects_choose_options() {
    let doc = page(
        r#"<body style="margin: 0"><select id="s" style="width: 100px"><option id="a" value="a">Apple</option>
        <option id="b">Banana</option></select><p id="p">Text</p></body>"#,
        1.0,
    );
    // SAFETY: `doc` is live, and the strings are nul-terminated.
    unsafe {
        let [s, a, b, p] = [c"s", c"a", c"b", c"p"].map(|id| sprig_document_element(doc, id.as_ptr(), SPRIG_NUL));
        assert_eq!(sprig_document_selected_option(doc, s), a);
        assert_eq!(sprig_document_selected_option(doc, p), SPRIG_NO_NODE);
        assert_eq!(text(sprig_document_value(doc, s)), "a");
        assert_eq!(sprig_document_is_open(doc, s), 0);
        assert_eq!(sprig_document_is_open(doc, p), -1);

        sprig_document_pointer_move(doc, 10.0, 8.0);
        sprig_document_pointer_down(doc, 10.0, 8.0, SPRIG_BUTTON_PRIMARY);
        let clicked = sprig_document_pointer_up(doc, 10.0, 8.0, SPRIG_BUTTON_PRIMARY);
        assert_eq!(clicked.outcome, SPRIG_OUTCOME_PRESSED);
        assert_eq!(sprig_document_is_open(doc, s), 1);

        assert!(sprig_document_select_option(doc, b));
        assert!(!sprig_document_select_option(doc, b));
        assert!(!sprig_document_select_option(doc, p), "not an option");
        assert_eq!(
            text(sprig_document_value(doc, s)),
            "Banana",
            "an option with no value is its text"
        );
        sprig_document_free(doc);
    }
}

#[test]
fn multiple_selects_choose_any_number() {
    let doc = page(
        r#"<body><select id="s" multiple><option id="a" selected>Apple</option><option id="b">Banana</option>
        </select><p id="p">Text</p></body>"#,
        1.0,
    );
    // SAFETY: `doc` is live, and the strings are nul-terminated.
    unsafe {
        let [s, a, b, p] = [c"s", c"a", c"b", c"p"].map(|id| sprig_document_element(doc, id.as_ptr(), SPRIG_NUL));
        assert_eq!(sprig_document_option_selected(doc, a), 1);
        assert_eq!(sprig_document_option_selected(doc, b), 0);
        assert_eq!(sprig_document_option_selected(doc, p), -1);
        assert!(sprig_document_select_option(doc, b));
        assert_eq!(sprig_document_option_selected(doc, a), 1, "multiple keeps the others");
        assert!(sprig_document_set_option_selected(doc, a, false));
        assert!(!sprig_document_set_option_selected(doc, a, false));
        assert_eq!(sprig_document_selected_option(doc, s), b);
        assert_eq!(sprig_document_is_open(doc, s), 0, "a list box never opens");
        sprig_document_free(doc);
    }
}

#[test]
fn stylesheet_origins_honor_user_overrides_and_validate_before_mutating() {
    let doc = page("<div id='c' style='width:90px !important;height:20px'></div>", 1.0);
    // SAFETY: the document stays live; the strings are NUL-terminated and output is writable.
    unsafe {
        let node = sprig_document_element(doc, c"c".as_ptr(), SPRIG_NUL);
        let mut rect = SprigRect::default();
        let name = c"preferences";
        let css = c"#c {width:40px !important}";
        assert_eq!(
            sprig_document_set_stylesheet_origin(
                doc,
                name.as_ptr(),
                SPRIG_NUL,
                css.as_ptr(),
                SPRIG_NUL,
                SPRIG_ORIGIN_USER
            ),
            SPRIG_OK
        );
        sprig_document_update(doc, 400, 240, 1.0);
        assert_eq!(sprig_document_element_rect(doc, node, &mut rect), SPRIG_OK);
        assert_eq!(rect.width, 40.0);
        assert_eq!(
            sprig_document_set_stylesheet_origin(
                doc,
                name.as_ptr(),
                SPRIG_NUL,
                c"#c {width:60px !important}".as_ptr(),
                SPRIG_NUL,
                99
            ),
            SPRIG_ERROR_RANGE
        );
        sprig_document_update(doc, 400, 240, 1.0);
        assert_eq!(sprig_document_element_rect(doc, node, &mut rect), SPRIG_OK);
        assert_eq!(rect.width, 40.0, "invalid origin did not replace the sheet");
        assert_eq!(
            sprig_document_set_stylesheet(doc, name.as_ptr(), SPRIG_NUL, css.as_ptr(), SPRIG_NUL),
            SPRIG_OK
        );
        sprig_document_update(doc, 400, 240, 1.0);
        assert_eq!(sprig_document_element_rect(doc, node, &mut rect), SPRIG_OK);
        assert_eq!(
            rect.width, 90.0,
            "replacing with author origin respects inline importance"
        );
        sprig_document_free(doc);
    }
}
