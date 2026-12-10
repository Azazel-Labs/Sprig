//! Focus domains through the C API: an editor's two panels share the focus, and a game playing inside keeps its
//! own.

#![allow(unsafe_code)]

use sprig_capi::document::*;
use sprig_capi::domain::*;

const PAGE: &str = "<body style='margin: 0'><button id=a>A</button><input id=t></body>";

fn page() -> *mut SprigDocument {
    // SAFETY: the HTML is `len` readable bytes.
    let doc = unsafe { sprig_document_from_html(PAGE.as_ptr().cast(), PAGE.len()) };
    assert!(!doc.is_null());
    // SAFETY: `doc` is live.
    unsafe { sprig_document_update(doc, 300, 200, 1.0) };
    doc
}

fn id(doc: *mut SprigDocument, id: &str) -> SprigNode {
    // SAFETY: `doc` is live and `id` is `len` readable bytes.
    unsafe { sprig_document_element(doc, id.as_ptr().cast(), id.len()) }
}

#[test]
fn panels_share_the_focus_and_a_game_keeps_its_own() {
    // SAFETY: every handle is live until freed at the end, and freed once.
    unsafe {
        let (editor, play) = (sprig_focus_domain_new(), sprig_focus_domain_new());
        let (outliner, details, game) = (page(), page(), page());
        assert_eq!(sprig_document_join_focus_domain(outliner, editor), 0);
        assert_eq!(sprig_document_join_focus_domain(details, editor), 0);
        assert_eq!(sprig_document_join_focus_domain(game, play), 0);
        assert!(!sprig_focus_domain_is_focused(editor, 1));

        let t = id(outliner, "t");
        assert!(sprig_document_focus(outliner, 1, t));
        assert_eq!(sprig_document_focused(outliner, 1), t);
        assert!(sprig_focus_domain_is_focused(editor, 1));
        // The game focusing its own button leaves the editor's focus alone.
        assert!(sprig_document_focus(game, 1, id(game, "a")));
        assert_eq!(sprig_document_focused(outliner, 1), t);
        // The other panel focusing takes it.
        let a = id(details, "a");
        assert!(sprig_document_focus(details, 1, a));
        assert_eq!(sprig_document_focused(outliner, 1), SPRIG_NO_NODE);
        assert_eq!(sprig_document_focused(details, 1), a);
        // Out of range users and null handles fail softly.
        assert_eq!(sprig_document_focused(details, 9), SPRIG_NO_NODE);
        assert!(!sprig_focus_domain_is_focused(std::ptr::null(), 1));
        // Leaving with a null domain keeps the focus as the document's own; the domain is left without it.
        assert_eq!(sprig_document_join_focus_domain(details, std::ptr::null()), 0);
        assert_eq!(sprig_document_focused(details, 1), a);
        assert!(!sprig_focus_domain_is_focused(editor, 1));
        // A domain freed while documents are in it goes on for them.
        sprig_focus_domain_free(editor);
        assert!(sprig_document_focus(outliner, 1, t));
        sprig_focus_domain_free(play);
        for doc in [outliner, details, game] {
            sprig_document_free(doc);
        }
    }
}
