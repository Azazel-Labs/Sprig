//! Hash maps with a fast hasher, for the keys Sprig makes and looks up every frame: atoms, glyph and mask keys,
//! indices. The standard library's hasher resists inputs chosen to collide, which costs several times as much
//! per key; nothing here hashes keys an attacker picks to slow a map down, and a page that tried would only
//! slow its own rendering. And [`Few`], a list that holds one item without allocating, for the many short lists
//! Sprig keeps per node, and [`SmallString`], a string that holds a short text the same way.

mod few;
pub use few::Few;
mod packed;
pub use packed::Packed;
mod small_string;
pub use small_string::SmallString;

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// A [`HashMap`] with [`FastHasher`].
pub type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;
/// A [`HashSet`] with [`FastHasher`].
pub type FastSet<K> = HashSet<K, BuildHasherDefault<FastHasher>>;

/// A multiply-and-add hasher: a word at a time, a multiply each.
#[derive(Clone, Copy, Default)]
pub struct FastHasher {
    hash: u64,
}

const K: u64 = 0xf135_7aea_2e62_a9c5;

impl FastHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.hash = self.hash.wrapping_add(word).wrapping_mul(K);
    }
}

impl Hasher for FastHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for &w in words {
            self.add(u64::from_le_bytes(w));
        }
        if !rest.is_empty() {
            let mut word = [0u8; 8];
            word[..rest.len()].copy_from_slice(rest);
            // The length too, so a short tail and the same bytes with zeros after differ.
            self.add(u64::from_le_bytes(word) ^ ((rest.len() as u64) << 59));
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        // Maps pick buckets by the low bits and tag them with the top ones: a multiply leaves its best bits at
        // the top, so turn some of them down to the bottom.
        self.hash.rotate_left(26)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::{BuildHasher, Hash};

    fn hash<T: Hash>(t: T) -> u64 {
        BuildHasherDefault::<FastHasher>::default().hash_one(t)
    }

    #[test]
    fn keys_that_differ_hash_apart() {
        assert_ne!(hash("ab"), hash("ab\0"));
        assert_ne!(hash((1u32, 2u32)), hash((2u32, 1u32)));
        assert_ne!(hash(0u64), hash(1u64));
        assert_eq!(hash("same"), hash("same"));
    }

    #[test]
    fn maps_work() {
        let mut m: FastMap<String, usize> = FastMap::default();
        for i in 0..1000 {
            m.insert(format!("key{i}"), i);
        }
        assert!((0..1000).all(|i| m[&format!("key{i}")] == i));
    }
}
