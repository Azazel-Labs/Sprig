#![allow(unsafe_code)]
use sprig_capi::{
    document::*, ffi::*, immediate::*, immediate_collections::*, immediate_layout::*, immediate_widgets::*,
};
use std::ffi::{CStr, c_void};
fn s(value: &CStr) -> SprigStr {
    SprigStr {
        ptr: value.as_ptr(),
        len: SPRIG_NUL,
    }
}
struct State {
    columns: [SprigColumn; 2],
    sort: SprigSort,
    selected: usize,
    cells: usize,
    flags: [bool; 2],
    lines: Vec<SprigLogLine>,
}
unsafe extern "C" fn cell(ui: *mut SprigUi, row: usize, column: usize, data: *mut c_void) {
    // SAFETY: State remains live for the callback; the borrowed column/sort/selection fields are not accessed.
    unsafe {
        // Access only the disjoint cell counter, since the table borrows other State fields during callbacks.
        let state = data.cast::<State>();
        (*state).cells += 1;
        let text = format!("{row}/{column}");
        sprig_ui_text(
            ui,
            SprigStr {
                ptr: text.as_ptr().cast(),
                len: text.len(),
            },
        );
    }
}
unsafe extern "C" fn build(ui: *mut SprigUi, data: *mut c_void) {
    // SAFETY: data points to a live State, all arrays/strings are initialized, and callbacks retain nothing.
    unsafe {
        let state = data.cast::<State>();
        let items = [s(c"one"), s(c"two")];
        sprig_ui_list_box_multi(ui, s(c"choices"), (*state).flags.as_mut_ptr(), items.as_ptr(), 2);
        sprig_ui_class(ui, s(c"limited"));
        sprig_ui_table(
            ui,
            s(c"table"),
            (*state).columns.as_mut_ptr(),
            2,
            &raw mut (*state).sort,
            100_000,
            &raw mut (*state).selected,
            Some(cell),
            data,
        );
        sprig_ui_class(ui, s(c"limited"));
        sprig_ui_log(ui, s(c"log"), (*state).lines.as_ptr(), (*state).lines.len());
    }
}
#[test]
fn large_collections_stay_virtualized_and_roundtrip_host_state() {
    // SAFETY: the document, context, buffers and callback state remain live for all calls below.
    unsafe {
        let doc = sprig_document_from_html(
            c"<body><style>.limited { height: 120px; width: 300px }</style></body>".as_ptr(),
            SPRIG_NUL,
        );
        let im = sprig_im_new(doc, 0);
        let mut state = State {
            columns: [
                SprigColumn {
                    name: s(c"Name"),
                    width: 140.0,
                    sortable: true,
                },
                SprigColumn {
                    name: s(c"Value"),
                    width: 100.0,
                    sortable: true,
                },
            ],
            sort: SprigSort {
                column: SPRIG_NO_SELECTION,
                descending: false,
            },
            selected: SPRIG_NO_SELECTION,
            cells: 0,
            flags: [true, false],
            lines: vec![
                SprigLogLine {
                    level: SPRIG_LOG_INFO,
                    text: s(c"Log entry")
                };
                40_000
            ],
        };
        let data = (&raw mut state).cast();
        for _ in 0..3 {
            assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_OK);
            assert_ne!(sprig_document_update(doc, 800, 600, 1.0), SPRIG_DAMAGE_ERROR);
        }
        assert!(
            state.cells > 0 && state.cells < 1000,
            "{} cells should be only visible rows",
            state.cells
        );
        assert_eq!(state.flags, [true, false]);
        assert_eq!(state.selected, SPRIG_NO_SELECTION);
        assert_eq!(state.sort.column, SPRIG_NO_SELECTION);
        for line in &mut state.lines {
            line.level = 99;
        }
        assert_eq!(sprig_im_frame(im, doc, Some(build), data), SPRIG_ERROR_RANGE);
        sprig_im_free(im);
        sprig_document_free(doc);
    }
}
