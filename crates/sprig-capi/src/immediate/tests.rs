use super::*;

unsafe extern "C" fn panic_in_widget(ui: *mut SprigUi, _: *mut c_void) {
    // SAFETY: ui is the builder passed to this callback; the simulated widget panic is caught by with_ui.
    unsafe {
        with_ui(ui, (), |_, _| -> Result<(), Fail> { panic!("test widget panic") });
    }
}

#[test]
fn widget_panics_do_not_cross_c_and_poison_both_handles() {
    use crate::document::{SPRIG_DAMAGE_ERROR, sprig_document_free, sprig_document_from_html, sprig_document_update};
    use crate::ffi::SPRIG_NUL;
    // SAFETY: all handles and strings remain live until the explicit frees; callbacks obey their scope.
    unsafe {
        let doc = sprig_document_from_html(c"<body></body>".as_ptr(), SPRIG_NUL);
        let im = sprig_im_new(doc, 0);
        assert_eq!(
            sprig_im_frame(im, doc, Some(panic_in_widget), std::ptr::null_mut()),
            SPRIG_ERROR_PANIC
        );
        assert_eq!(
            sprig_im_frame(im, doc, Some(panic_in_widget), std::ptr::null_mut()),
            SPRIG_ERROR_STATE
        );
        assert_eq!(sprig_document_update(doc, 100, 100, 1.0), SPRIG_DAMAGE_ERROR);
        sprig_im_free(im);
        sprig_document_free(doc);
    }
}
