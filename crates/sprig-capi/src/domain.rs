//! Each user's focus, and focus domains: documents that share it, apart from those that keep their own.

use sprig::{FocusDomain, FocusFrom, User};

use crate::document::{SPRIG_NO_NODE, SprigDocument, SprigNode, handle_of};
use crate::ffi::{Fail, SprigStatus, free, guard, with, with_status};

/// A group of documents that share each user's focus, as one window's panels do: focusing an element in one takes
/// that user's focus out of the others. Documents in other domains, or in none, keep their own: a game's UI
/// playing inside an editor focuses its elements without moving the editor's focus. Make one with
/// [`sprig_focus_domain_new`], put documents in it with [`sprig_document_join_focus_domain`], and free it with
/// [`sprig_focus_domain_free`] (the documents in it stay in it until they leave or are freed).
///
/// A domain doesn't route input: which document gets a user's keys is the host's to say. Within a domain, the one
/// [`sprig_document_focused`] names an element of is where they go. It can be used from any thread.
pub struct SprigFocusDomain {
    domain: FocusDomain,
}

/// Makes a focus domain with no documents in it yet.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_focus_domain_new() -> *mut SprigFocusDomain {
    guard(std::ptr::null_mut(), || {
        Ok(Box::into_raw(Box::new(SprigFocusDomain {
            domain: FocusDomain::new(),
        })))
    })
}

/// Frees a focus domain. Null does nothing. The documents in it go on sharing their focus until they leave it.
///
/// # Safety
///
/// `domain` is null or a focus domain from this library that isn't used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_focus_domain_free(domain: *mut SprigFocusDomain) {
    // SAFETY: the caller promises `domain` is null or a domain made by `Box::into_raw` and not used again.
    unsafe { free(domain) }
}

/// Whether a document in `domain` has `user`'s focus (1 to 8). False for null or a user out of range.
///
/// # Safety
///
/// `domain` is null or a live focus domain.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_focus_domain_is_focused(domain: *const SprigFocusDomain, user: u32) -> bool {
    // SAFETY: the caller promises `domain` is null or live; a domain is only read, from any thread.
    let Some(d) = (unsafe { domain.as_ref() }) else {
        return false;
    };
    user_of(user).is_ok_and(|u| d.domain.is_focused(u))
}

/// Puts `doc` in `domain`, out of the one it was in, or takes it out of any with a null `domain`. A document that
/// joins keeps a user's focus only if no other document there has it; one that leaves keeps its focus as its own.
///
/// # Safety
///
/// `doc` is null or a live document; `domain` is null or a live focus domain.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_join_focus_domain(
    doc: *mut SprigDocument,
    domain: *const SprigFocusDomain,
) -> SprigStatus {
    // SAFETY: the caller promises `domain` is null or live.
    let domain = unsafe { domain.as_ref() }.map(|d| d.domain.clone());
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with_status(doc, |d| {
            match &domain {
                Some(domain) => d.doc.join_focus_domain(domain),
                None => d.doc.leave_focus_domain(),
            }
            Ok(())
        })
    }
}

/// The element that has `user`'s focus (1 to 8) in `doc`, or [`SPRIG_NO_NODE`]: none once another document in its
/// focus domain took it.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_focused(doc: *mut SprigDocument, user: u32) -> SprigNode {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, SPRIG_NO_NODE, |d| {
            Ok(d.doc.focused(user_of(user)?).map_or(SPRIG_NO_NODE, handle_of))
        })
    }
}

/// Moves `user`'s focus (1 to 8) to `node`, as a program does (shown unless their last focus was from a pointer),
/// or takes it away with [`SPRIG_NO_NODE`]. In a focus domain, it takes the user's focus from the other documents
/// there. Returns whether it moved: an element that can't take the focus leaves it where it was.
///
/// # Safety
///
/// `doc` is null or a live document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_focus(doc: *mut SprigDocument, user: u32, node: SprigNode) -> bool {
    // SAFETY: the caller promises `doc` is null or live.
    unsafe {
        with(doc, false, |d| {
            let user = user_of(user)?;
            let node = if node == SPRIG_NO_NODE {
                None
            } else {
                Some(d.node(node)?)
            };
            Ok(d.doc.focus(user, node, FocusFrom::Script))
        })
    }
}

pub(crate) fn user_of(user: u32) -> Result<User, Fail> {
    u8::try_from(user)
        .ok()
        .and_then(User::new)
        .ok_or_else(|| Fail::range(format!("user {user} isn't from 1 to 8")))
}
