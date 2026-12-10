//! Focus domains: documents that share each user's focus, as an editor's panels do, apart from documents that
//! keep their own, as a game running inside that editor does. Without one, every document keeps its own focus.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sprig_dom::USERS;

use crate::{Document, FocusFrom, User};

/// A group of documents that share each user's focus: focusing an element in one takes that user's focus out of
/// the others, so at most one of them has it, as one window's panels do. Documents in other domains (or in
/// none) keep their own: a game's UI playing inside an editor focuses its elements without moving the editor's
/// focus, though both are Sprig documents.
///
/// A domain doesn't route input: which documents get a user's keys is the host's to say. Within a domain, the
/// one whose [`Document::focused`] is `Some` for that user is where they go.
///
/// It's a cheap handle: clones are the same domain, and it can go to other threads with the documents.
#[derive(Clone, Default)]
pub struct FocusDomain(Arc<Shared>);

#[derive(Default)]
struct Shared {
    /// For each user, the member holding their focus; 0 for none.
    holders: [AtomicU64; USERS as usize],
    /// The last member number handed out.
    members: AtomicU64,
}

impl FocusDomain {
    /// A new domain, with no documents in it yet.
    pub fn new() -> FocusDomain {
        FocusDomain::default()
    }

    /// Whether `self` and `other` are the same domain.
    pub fn same(&self, other: &FocusDomain) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Whether a document in the domain has `user`'s focus.
    pub fn is_focused(&self, user: User) -> bool {
        self.holder(user) != 0
    }

    fn holder(&self, user: User) -> u64 {
        self.0.holders[user.index()].load(Ordering::Acquire)
    }
}

impl fmt::Debug for FocusDomain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("FocusDomain").field(&Arc::as_ptr(&self.0)).finish()
    }
}

/// A document's place in a domain.
#[derive(Debug)]
pub(crate) struct Membership {
    domain: FocusDomain,
    /// This document's number in it, from 1.
    id: u64,
}

impl Document {
    /// Puts the document in `domain`, out of the one it was in: from now on it shares each user's focus with the
    /// other documents there (see [`FocusDomain`]). The document keeps a user's focus only if no other document
    /// there has it; otherwise it's taken away now.
    pub fn join_focus_domain(&mut self, domain: &FocusDomain) {
        if self.domain.as_ref().is_some_and(|m| m.domain.same(domain)) {
            return;
        }
        self.leave_focus_domain();
        let id = domain.0.members.fetch_add(1, Ordering::Relaxed) + 1;
        self.domain = Some(Membership {
            domain: domain.clone(),
            id,
        });
        for i in 1..=USERS {
            let user = User::new(i).expect("a user");
            if self.held_focus(user).is_some() {
                let free = domain.0.holders[user.index()].compare_exchange(0, id, Ordering::AcqRel, Ordering::Acquire);
                if free.is_err() {
                    self.move_focus(user, None, FocusFrom::Script);
                }
            }
        }
    }

    /// Takes the document out of its focus domain, if it's in one: it keeps its users' focus, its own again.
    pub fn leave_focus_domain(&mut self) {
        let Some(m) = self.domain.take() else {
            return;
        };
        for h in &m.domain.0.holders {
            let _ = h.compare_exchange(m.id, 0, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    /// The focus domain the document is in, if any.
    pub fn focus_domain(&self) -> Option<&FocusDomain> {
        self.domain.as_ref().map(|m| &m.domain)
    }

    /// For live reload: puts the document in `old`'s domain, if it's in one and this isn't, to take over the
    /// focus it holds there; [`Document::let_go_of_domain`] lets go of what's left of `old`'s once it has.
    pub(crate) fn join_domain_of(&mut self, old: &Document) {
        if let (None, Some(m)) = (&self.domain, &old.domain) {
            let id = m.domain.0.members.fetch_add(1, Ordering::Relaxed) + 1;
            self.domain = Some(Membership {
                domain: m.domain.clone(),
                id,
            });
        }
    }

    /// For live reload: lets go of the focus `old`, the page this document replaces, still holds in their domain
    /// (one whose focused element is gone from this version).
    pub(crate) fn let_go_of_domain(&self, old: &Document) {
        if let (Some(mine), Some(m)) = (&self.domain, &old.domain)
            && mine.domain.same(&m.domain)
        {
            for h in &m.domain.0.holders {
                let _ = h.compare_exchange(m.id, 0, Ordering::AcqRel, Ordering::Acquire);
            }
        }
    }

    /// Whether another document in this one's domain took `user`'s focus since this one last had it: its
    /// element still holds the focus here until [`Document::sync_focus_domain`].
    pub(crate) fn focus_lost(&self, user: User) -> bool {
        self.domain.as_ref().is_some_and(|m| m.domain.holder(user) != m.id)
    }

    /// Tells the document's domain that `user`'s focus moved here to an element, or away with `None`.
    pub(crate) fn claim_focus(&mut self, user: User, focused: bool) {
        if let Some(m) = &self.domain {
            let h = &m.domain.0.holders[user.index()];
            if focused {
                h.store(m.id, Ordering::Release);
            } else {
                let _ = h.compare_exchange(m.id, 0, Ordering::AcqRel, Ordering::Acquire);
            }
        }
    }

    /// Takes away the focus another document in the domain took: the element stops matching `:focus`, editing
    /// in it ends, and the user's on-screen keyboard closes.
    pub(crate) fn sync_focus_domain(&mut self) {
        if self.domain.is_none() {
            return;
        }
        for i in 1..=USERS {
            let user = User::new(i).expect("a user");
            if self.held_focus(user).is_some() && self.focus_lost(user) {
                // Not this document's to give up in the domain: another has it.
                let m = self.domain.take();
                self.move_focus(user, None, FocusFrom::Script);
                self.domain = m;
            }
        }
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        self.leave_focus_domain();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ElementState, NodeId, Viewport};

    const PAGE: &str = "<body style='margin: 0'><button id=a>A</button><input id=t value=hi></body>";

    fn viewport() -> Viewport {
        Viewport {
            width: 300.0,
            height: 200.0,
            auto_height: false,
        }
    }

    fn page() -> Document {
        let mut doc = Document::from_html("panel.html", PAGE);
        doc.update(viewport());
        doc
    }

    fn id(doc: &Document, id: &str) -> NodeId {
        doc.element_by_id(id).unwrap()
    }

    fn has_focus(doc: &Document, node: NodeId) -> bool {
        doc.tree().node(node).state.contains(ElementState::FOCUS)
    }

    const U: User = User::FIRST;

    #[test]
    fn documents_in_a_domain_share_each_users_focus() {
        let editor = FocusDomain::new();
        let (mut outliner, mut details) = (page(), page());
        outliner.join_focus_domain(&editor);
        details.join_focus_domain(&editor);
        let (t, a) = (id(&outliner, "t"), id(&details, "a"));
        assert!(outliner.focus(U, Some(t), FocusFrom::Pointer));
        assert_eq!(outliner.editing(U), Some(t));
        assert!(editor.is_focused(U));
        // Focusing in the other panel takes it: at once for what the first reports, and its element lets go at
        // its next update.
        assert!(details.focus(U, Some(a), FocusFrom::Keyboard));
        assert_eq!(outliner.focused(U), None);
        assert_eq!(details.focused(U), Some(a));
        outliner.update(viewport());
        assert!(!has_focus(&outliner, t));
        assert_eq!(outliner.editing(U), None);
        // Focusing the same element again takes it back.
        assert!(outliner.focus(U, Some(t), FocusFrom::Pointer));
        assert_eq!(details.focused(U), None);
        details.update(viewport());
        assert!(!has_focus(&details, a) && has_focus(&outliner, t));
        // Taking the focus away leaves the domain without it.
        outliner.focus(U, None, FocusFrom::Script);
        assert!(!editor.is_focused(U));
    }

    #[test]
    fn other_domains_and_users_keep_their_own_focus() {
        let (editor, play) = (FocusDomain::new(), FocusDomain::new());
        let (mut details, mut game, mut loose) = (page(), page(), page());
        details.join_focus_domain(&editor);
        game.join_focus_domain(&play);
        let a = id(&details, "a");
        details.focus(U, Some(a), FocusFrom::Keyboard);
        // The game playing in the editor focuses its own elements without moving the editor's focus, as does a
        // document in no domain.
        game.focus(U, Some(id(&game, "a")), FocusFrom::Pointer);
        loose.focus(U, Some(id(&loose, "t")), FocusFrom::Pointer);
        details.update(viewport());
        assert_eq!(details.focused(U), Some(a));
        assert!(has_focus(&details, a));
        // A second user in the other panel doesn't take the first's.
        let mut outliner = page();
        outliner.join_focus_domain(&editor);
        let second = User::new(2).unwrap();
        outliner.focus(second, Some(id(&outliner, "t")), FocusFrom::Pointer);
        details.update(viewport());
        assert_eq!(details.focused(U), Some(a));
        assert_eq!(details.focused(second), None);
    }

    #[test]
    fn joining_leaving_and_dropping() {
        let editor = FocusDomain::new();
        let (mut first, mut second) = (page(), page());
        first.join_focus_domain(&editor);
        first.focus(U, Some(id(&first, "a")), FocusFrom::Keyboard);
        // A document joining with a focus another there holds gives its own up.
        let t = id(&second, "t");
        second.focus(U, Some(t), FocusFrom::Pointer);
        second.join_focus_domain(&editor);
        assert_eq!(second.focused(U), None);
        assert!(!has_focus(&second, t));
        assert!(first.focused(U).is_some());
        // Leaving lets go of the domain's focus, and the document keeps it as its own.
        first.leave_focus_domain();
        assert!(!editor.is_focused(U));
        assert!(first.focused(U).is_some() && first.focus_domain().is_none());
        // A dropped document lets go too.
        second.focus(U, Some(t), FocusFrom::Pointer);
        assert!(editor.is_focused(U));
        assert!(second.focus_domain().is_some_and(|d| d.same(&editor)));
        drop(second);
        assert!(!editor.is_focused(U));
    }

    #[test]
    fn a_reloaded_page_takes_over_the_focus_in_its_domain() {
        let editor = FocusDomain::new();
        let (mut old, mut other) = (page(), page());
        old.join_focus_domain(&editor);
        other.join_focus_domain(&editor);
        old.focus(U, Some(id(&old, "t")), FocusFrom::Pointer);
        let mut new = Document::from_html("panel.html", PAGE);
        new.keep_state_from(&old);
        drop(old);
        assert!(new.focus_domain().is_some_and(|d| d.same(&editor)));
        assert_eq!(new.focused(U), new.element_by_id("t"));
        assert!(editor.is_focused(U));
        other.focus(U, Some(id(&other, "a")), FocusFrom::Keyboard);
        assert_eq!(new.focused(U), None);
        // A version without the focused element lets go of the domain's focus.
        let mut gone = Document::from_html("panel.html", "<body><p>no fields</p></body>");
        gone.keep_state_from(&other);
        drop(other);
        assert!(!editor.is_focused(U));
    }

    #[test]
    fn domains_go_to_other_threads() {
        fn send_sync<T: Send + Sync>() {}
        fn send<T: Send>() {}
        send_sync::<FocusDomain>();
        send::<Document>();
    }
}
