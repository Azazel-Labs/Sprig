//! The page's classes widgets have from [`crate::Ui::class`], kept once each.

use std::sync::Arc;

use sprig_hash::FastMap;

use crate::NO_CLASSES;

/// The class strings slots have from [`Ui::class`], one copy of each however many widgets have it, counted so that
/// one no widget has any more is let go of (a page may make them up as it goes, one per row).
#[derive(Default)]
pub(crate) struct ClassSets {
    pub(crate) by_text: FastMap<Arc<str>, u32>,
    /// By entry: its text (`None` once let go of) and how many slots have it.
    pub(crate) entries: Vec<(Option<Arc<str>>, u32)>,
    /// Entries let go of, to use again.
    free: Vec<u32>,
}

impl ClassSets {
    /// Entry `e`'s text.
    pub(crate) fn text(&self, e: u32) -> &str {
        self.entries
            .get(e as usize)
            .and_then(|(t, _)| t.as_deref())
            .unwrap_or("")
    }

    /// One slot more has `text`: its entry ([`NO_CLASSES`] for none), made if no slot has it yet.
    pub(crate) fn take(&mut self, text: &str) -> u32 {
        if text.is_empty() {
            return NO_CLASSES;
        }
        let e = match self.by_text.get(text) {
            Some(&e) => e,
            None => {
                let shared: Arc<str> = text.into();
                let e = match self.free.pop() {
                    Some(e) => {
                        self.entries[e as usize].0 = Some(shared.clone());
                        e
                    }
                    None => {
                        self.entries.push((Some(shared.clone()), 0));
                        (self.entries.len() - 1) as u32
                    }
                };
                self.by_text.insert(shared, e);
                e
            }
        };
        self.entries[e as usize].1 += 1;
        e
    }

    /// One slot fewer has entry `e`: let go of when none has.
    pub(crate) fn release(&mut self, e: u32) {
        let Some((text, count)) = self.entries.get_mut(e as usize) else {
            return;
        };
        *count -= 1;
        if *count == 0
            && let Some(t) = text.take()
        {
            self.by_text.remove(&*t);
            self.free.push(e);
        }
    }
}
