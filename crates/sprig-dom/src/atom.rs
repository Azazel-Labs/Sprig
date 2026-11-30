//! Interned names: tags, classes, ids and attribute names compare as integers.

use std::collections::HashMap;

/// An interned string; compare atoms from the same [`Atoms`] only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Atom(u32);

/// The intern table a document's tree and style sheets share.
#[derive(Clone, Debug, Default)]
pub struct Atoms {
    map: HashMap<Box<str>, Atom>,
    names: Vec<Box<str>>,
}

impl Atoms {
    pub fn intern(&mut self, s: &str) -> Atom {
        if let Some(&a) = self.map.get(s) {
            return a;
        }
        let a = Atom(self.names.len() as u32);
        self.names.push(s.into());
        self.map.insert(s.into(), a);
        a
    }

    /// The atom for `s` if it was ever interned: a selector naming a class no element has can't match.
    pub fn get(&self, s: &str) -> Option<Atom> {
        self.map.get(s).copied()
    }

    pub fn name(&self, a: Atom) -> &str {
        &self.names[a.0 as usize]
    }
}
