//! Interned names: tags, classes, ids and attribute names compare as integers.

use std::num::NonZeroU32;

use sprig_hash::FastMap;

/// An interned string; compare atoms from the same [`Atoms`] only.
///
/// Its index plus one, never zero, so that an `Option<Atom>` (an element's id) takes no more room than an atom.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Atom(NonZeroU32);

impl Atom {
    fn at(index: usize) -> Atom {
        Atom(NonZeroU32::new(index as u32 + 1).expect("fewer than u32::MAX names"))
    }

    /// Its place in its [`Atoms`], counting from 0 in the order names were first interned.
    #[inline]
    pub(crate) fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }
}

/// As the index it is, `Atom(0)` for the first name.
impl std::fmt::Debug for Atom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Atom").field(&self.index()).finish()
    }
}

/// The intern table a document's tree and style sheets share.
#[derive(Clone, Debug, Default)]
pub struct Atoms {
    map: FastMap<Box<str>, Atom>,
    names: Vec<Box<str>>,
    /// `svg`'s atom once interned, asked for with every text that changes (is it in a drawing?).
    svg: Option<Atom>,
}

impl Atoms {
    pub fn intern(&mut self, s: &str) -> Atom {
        if let Some(&a) = self.map.get(s) {
            return a;
        }
        let a = Atom::at(self.names.len());
        self.names.push(s.into());
        self.map.insert(s.into(), a);
        if s == "svg" {
            self.svg = Some(a);
        }
        a
    }

    /// [`Atoms::get`] of `svg`, without looking it up.
    pub fn svg(&self) -> Option<Atom> {
        self.svg
    }

    /// The atom for `s` if it was ever interned: a selector naming a class no element has can't match.
    pub fn get(&self, s: &str) -> Option<Atom> {
        self.map.get(s).copied()
    }

    /// How many names are interned: every atom's index is below it.
    pub(crate) fn len(&self) -> usize {
        self.names.len()
    }

    pub fn name(&self, a: Atom) -> &str {
        &self.names[a.index()]
    }
}
