//! Interned names: tags, classes, ids and attribute names compare as integers.

use sprig_hash::FastMap;

/// An interned string; compare atoms from the same [`Atoms`] only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Atom(u32);

impl Atom {
    /// Its place in its [`Atoms`], counting from 0 in the order names were first interned.
    pub(crate) fn index(self) -> usize {
        self.0 as usize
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
        let a = Atom(self.names.len() as u32);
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
        &self.names[a.0 as usize]
    }
}
