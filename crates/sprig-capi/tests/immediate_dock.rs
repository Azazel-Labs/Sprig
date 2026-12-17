#![allow(unsafe_code)]
use sprig_capi::{
    classes::*, document::*, ffi::*, immediate::*, immediate_dock::*, immediate_widgets::*, input::*, markup::*,
    strings::*, tree::*,
};
use std::ffi::{CStr, c_void};

fn s(value: &CStr) -> SprigStr {
    SprigStr {
        ptr: value.as_ptr(),
        len: SPRIG_NUL,
    }
}

/// What the frame builds from, and what it saw.
struct State {
    layout: *mut SprigString,
    names: Vec<String>,
    response: SprigUiResponse,
}

unsafe extern "C" fn panel(ui: *mut SprigUi, name: SprigStr, data: *mut c_void) {
    // SAFETY: data is the live State, and name is readable for its length and NUL-terminated.
    unsafe {
        let state = data.cast::<State>();
        let bytes = std::slice::from_raw_parts(name.ptr.cast::<u8>(), name.len);
        assert_eq!(*name.ptr.add(name.len), 0);
        (*state).names.push(String::from_utf8(bytes.to_vec()).unwrap());
        sprig_ui_text(ui, name);
    }
}

unsafe extern "C" fn build(ui: *mut SprigUi, data: *mut c_void) {
    // SAFETY: data is the live State; the dock borrows only the layout string, which the panels don't touch.
    unsafe {
        let state = data.cast::<State>();
        (*state).response = sprig_ui_dock(ui, s(c"dock"), (*state).layout, Some(panel), data);
    }
}

unsafe fn text(layout: *mut SprigString) -> String {
    // SAFETY: the caller gives a live string; the view is copied before the next call.
    unsafe {
        let v = sprig_string_get(layout);
        String::from_utf8(std::slice::from_raw_parts(v.ptr.cast::<u8>(), v.len).to_vec()).unwrap()
    }
}

#[test]
fn a_dock_builds_its_shown_panels_and_writes_back_what_the_user_changes() {
    // SAFETY: the document, context, string and state stay live for all the calls below.
    unsafe {
        let doc = sprig_document_from_html(c"<body></body>".as_ptr(), SPRIG_NUL);
        let im = sprig_im_new(doc, 0);
        let start = c"h0.5([A|B],[C])";
        let layout = sprig_string_new(start.as_ptr(), SPRIG_NUL);
        let mut state = State {
            layout,
            names: Vec::new(),
            response: SprigUiResponse::default(),
        };
        let data = (&raw mut state).cast();
        let frame = |state: *mut State| {
            (*state).names.clear();
            assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_OK);
            assert_ne!(sprig_document_update(doc, 800, 600, 1.0), SPRIG_DAMAGE_ERROR);
        };
        frame(&raw mut state);
        frame(&raw mut state);
        assert_eq!(state.names, ["A", "C"], "only the shown panels are built");
        assert!(!state.response.changed);

        // Tab A, at the dock's top left, dragged onto the right edge of C's stack.
        let mut r = SprigRect::default();
        assert_eq!(
            sprig_document_element_rect(doc, state.response.node, &raw mut r),
            SPRIG_OK
        );
        let (from, to) = ((r.x + 12.0, r.y + 10.0), (r.x + r.width - 10.0, r.y + r.height * 0.5));
        sprig_document_pointer_down(doc, from.0, from.1, 0);
        frame(&raw mut state);
        sprig_document_pointer_move(doc, (from.0 + to.0) / 2.0, to.1);
        frame(&raw mut state);
        sprig_document_pointer_move(doc, to.0, to.1);
        frame(&raw mut state);
        sprig_document_pointer_up(doc, to.0, to.1, 0);
        frame(&raw mut state);
        assert!(state.response.changed);
        assert_eq!(text(layout), "h0.5([B],h0.5([C],[A]))");
        frame(&raw mut state);
        assert_eq!(state.names, ["B", "C", "A"]);

        // The host sets a layout of its own.
        let reset = c"v0.3([*A|B|C],[D])";
        assert_eq!(sprig_string_set(layout, reset.as_ptr(), SPRIG_NUL), SPRIG_OK);
        frame(&raw mut state);
        assert_eq!(state.names, ["A", "D"]);

        // A string that isn't a layout fails, saying so.
        let bad = c"h0.5([A]";
        assert_eq!(sprig_string_set(layout, bad.as_ptr(), SPRIG_NUL), SPRIG_OK);
        assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_ERROR_FORMAT);
        sprig_string_free(layout);
        sprig_im_free(im);
        sprig_document_free(doc);
    }
}

/// What a dock with options builds from, and what its callbacks saw.
struct Hosted {
    layout: *mut SprigString,
    options: SprigDockOptions,
    asked: Vec<String>,
    menus: Vec<String>,
    response: SprigUiResponse,
}

unsafe fn name_of(name: SprigStr) -> String {
    // SAFETY: the caller gives a view readable for its length.
    unsafe { String::from_utf8(std::slice::from_raw_parts(name.ptr.cast::<u8>(), name.len).to_vec()).unwrap() }
}

unsafe extern "C" fn hosted_panel(ui: *mut SprigUi, name: SprigStr, _: *mut c_void) {
    // SAFETY: ui is the scoped builder; name is readable.
    unsafe {
        sprig_ui_text(ui, name);
    }
}

unsafe extern "C" fn tab_menu(ui: *mut SprigUi, name: SprigStr, data: *mut c_void) {
    // SAFETY: data is the live Hosted; ui is the scoped builder.
    unsafe {
        (*data.cast::<Hosted>()).menus.push(name_of(name));
        sprig_ui_menu_item(ui, s(c"Host item"), s(c""));
    }
}

unsafe extern "C" fn may_close(name: SprigStr, data: *mut c_void) -> bool {
    // SAFETY: data is the live Hosted.
    unsafe {
        let name = name_of(name);
        let keep = name == "D";
        (*data.cast::<Hosted>()).asked.push(name);
        !keep
    }
}

unsafe extern "C" fn build_hosted(ui: *mut SprigUi, data: *mut c_void) {
    // SAFETY: data is the live Hosted; the dock borrows only the layout string and options.
    unsafe {
        let h = data.cast::<Hosted>();
        (*h).response = sprig_ui_dock_with(
            ui,
            s(c"dock"),
            (*h).layout,
            &raw const (*h).options,
            Some(hosted_panel),
            data,
        );
    }
}

/// The elements under `root` with class `class` (and text `text`, when given), in document order.
unsafe fn find(doc: *mut SprigDocument, root: SprigNode, class: &CStr, text: Option<&str>) -> Vec<SprigNode> {
    // SAFETY: doc is live; every view read is copied before the next call.
    unsafe {
        let id = sprig_document_class(doc, class.as_ptr(), SPRIG_NUL);
        let mut found = Vec::new();
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            let mut has = false;
            if sprig_document_has_class_id(doc, n, id, &raw mut has) == SPRIG_OK
                && has
                && text.is_none_or(|t| name_of(sprig_document_text_content(doc, n)) == t)
            {
                found.push(n);
            }
            let mut children = Vec::new();
            let mut c = sprig_document_first_child(doc, n);
            while c != SPRIG_NO_NODE {
                children.push(c);
                c = sprig_document_next_sibling(doc, c);
            }
            stack.extend(children.into_iter().rev());
        }
        found
    }
}

/// Where menu item `item` is drawn in a context menu opened at `at`: element rects are laid out, and a popup is
/// laid out at the page's top left, then moved where it opens.
unsafe fn item_at(doc: *mut SprigDocument, item: SprigNode, at: (f32, f32)) -> (f32, f32) {
    // SAFETY: doc is live.
    let (x, y) = unsafe { center_of(doc, item) };
    (at.0 + x, at.1 + y)
}

unsafe fn center_of(doc: *mut SprigDocument, n: SprigNode) -> (f32, f32) {
    // SAFETY: doc is live.
    unsafe {
        let mut r = SprigRect::default();
        assert_eq!(sprig_document_element_rect(doc, n, &raw mut r), SPRIG_OK);
        (r.x + r.width / 2.0, r.y + r.height / 2.0)
    }
}

#[test]
fn a_hosts_options_choose_what_closes_and_its_tab_menu_items() {
    // SAFETY: the document, context, string, options and state stay live for all the calls below.
    unsafe {
        let doc = sprig_document_from_html(c"<body></body>".as_ptr(), SPRIG_NUL);
        let im = sprig_im_new(doc, 0);
        let layout = sprig_string_new(c"[A|B|C|D|E]".as_ptr(), SPRIG_NUL);
        let b = [SprigDockPanelOptions {
            name: s(c"B"),
            flags: SPRIG_DOCK_DEFAULT,
            groups: s(c""),
        }];
        let mut state = Hosted {
            layout,
            options: SprigDockOptions {
                defaults: SprigDockPanelOptions {
                    name: s(c""),
                    flags: SPRIG_DOCK_DEFAULT | SPRIG_DOCK_CLOSABLE,
                    groups: s(c""),
                },
                panels: b.as_ptr(),
                panel_count: b.len(),
                locked: false,
                no_tab_menu: false,
                hidden_actions: SPRIG_DOCK_ACTION_CLOSE_ALL,
                tab_menu: Some(tab_menu),
                may_close: Some(may_close),
            },
            asked: Vec::new(),
            menus: Vec::new(),
            response: SprigUiResponse::default(),
        };
        let data = (&raw mut state).cast();
        let frame = || {
            assert_eq!(sprig_im_frame(im, doc, Some(build_hosted), data), SPRIG_OK);
            assert_ne!(sprig_document_update(doc, 800, 600, 1.0), SPRIG_DAMAGE_ERROR);
        };
        frame();
        frame();
        let dock = state.response.node;
        // Every tab but B's has a close button.
        assert_eq!(find(doc, dock, c"sp-dock-close", None).len(), 4);

        // C's right click opens its menu, with the host's item and without the hidden Close all.
        let c = find(doc, dock, c"sp-dock-tab", Some("C"))[0];
        let at = center_of(doc, c);
        sprig_document_pointer_down(doc, at.0, at.1, SPRIG_BUTTON_SECONDARY);
        frame();
        frame();
        // Built each frame it's open, for that tab alone.
        state.menus.dedup();
        assert_eq!(state.menus, ["C"]);
        assert!(find(doc, dock, c"sp-mitem", Some("Host item")).len() == 1);
        assert!(find(doc, dock, c"sp-mitem", Some("Close all")).is_empty());
        // Close all to the left: A goes, and B, which can't close, stays.
        let left = find(doc, dock, c"sp-mitem", Some("Close all to the left"))[0];
        let (x, y) = item_at(doc, left, at);
        sprig_document_pointer_down(doc, x, y, SPRIG_BUTTON_PRIMARY);
        sprig_document_pointer_up(doc, x, y, SPRIG_BUTTON_PRIMARY);
        frame();
        frame();
        assert_eq!(text(layout), "[B|C|D|E]");

        // Close all to the right: the host keeps D.
        let c = find(doc, dock, c"sp-dock-tab", Some("C"))[0];
        let at = center_of(doc, c);
        sprig_document_pointer_down(doc, at.0, at.1, SPRIG_BUTTON_SECONDARY);
        frame();
        frame();
        let right = find(doc, dock, c"sp-mitem", Some("Close all to the right"))[0];
        let (x, y) = item_at(doc, right, at);
        sprig_document_pointer_down(doc, x, y, SPRIG_BUTTON_PRIMARY);
        sprig_document_pointer_up(doc, x, y, SPRIG_BUTTON_PRIMARY);
        frame();
        frame();
        assert_eq!(text(layout), "[B|C|D]");
        assert_eq!(state.asked, ["A", "D", "E"]);

        // Locked, nothing closes: no close buttons.
        state.options.locked = true;
        frame();
        frame();
        assert!(find(doc, dock, c"sp-dock-close", None).is_empty());
        sprig_string_free(layout);
        sprig_im_free(im);
        sprig_document_free(doc);
    }
}
