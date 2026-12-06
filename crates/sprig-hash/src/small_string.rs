//! A string kept in place while it's short: most texts in a UI are a word or a number, and most attribute values
//! a class name, and those then cost no allocation of their own.

use std::borrow::Borrow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;

/// The longest string kept in place, in bytes.
pub const INLINE: usize = 22;

/// A string that holds up to `INLINE` (22) bytes in place and longer ones in a `String`. It reads as a `str`.
#[derive(Clone)]
pub struct SmallString(Repr);

#[derive(Clone)]
enum Repr {
    Inline {
        len: u8,
        bytes: [u8; INLINE],
    },
    /// A longer string, or a shorter one in memory kept from when it was longer.
    Heap(String),
}

impl SmallString {
    pub const fn new() -> SmallString {
        SmallString(Repr::Inline {
            len: 0,
            bytes: [0; INLINE],
        })
    }

    /// The text. A short one's bytes are checked to be UTF-8 on the way (they always are), which costs a call:
    /// to compare, hash, measure or copy it, [`SmallString::as_bytes`] and the methods here don't.
    #[inline]
    pub fn as_str(&self) -> &str {
        match &self.0 {
            // Only whole strs are ever copied in, so the bytes are always valid UTF-8.
            Repr::Inline { len, bytes } => std::str::from_utf8(&bytes[..usize::from(*len)]).unwrap_or_default(),
            Repr::Heap(s) => s,
        }
    }

    /// The text's UTF-8 bytes, read without checking them.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        match &self.0 {
            Repr::Inline { len, bytes } => &bytes[..usize::from(*len)],
            Repr::Heap(s) => s.as_bytes(),
        }
    }

    /// Its length in bytes, as `str::len` but without reading it as a `str`.
    #[inline]
    pub fn len(&self) -> usize {
        match &self.0 {
            Repr::Inline { len, .. } => usize::from(*len),
            Repr::Heap(s) => s.len(),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Appends `s`, as [`SmallString::push_str`], copying its bytes straight across when they fit in place.
    pub fn push_small(&mut self, s: &SmallString) {
        if let Repr::Inline { len, bytes } = &mut self.0 {
            let at = usize::from(*len);
            let more = s.as_bytes();
            if at + more.len() <= INLINE {
                // Whole strs on both sides, so still UTF-8.
                bytes[at..at + more.len()].copy_from_slice(more);
                *len = (at + more.len()) as u8;
                return;
            }
        }
        self.push_str(s);
    }

    /// Empties the string, keeping any memory it has.
    pub fn clear(&mut self) {
        match &mut self.0 {
            Repr::Inline { len, .. } => *len = 0,
            Repr::Heap(s) => s.clear(),
        }
    }

    /// Makes it `s`, keeping any memory it has.
    pub fn set(&mut self, s: &str) {
        self.clear();
        self.push_str(s);
    }

    pub fn push_str(&mut self, s: &str) {
        match &mut self.0 {
            Repr::Inline { len, bytes } => {
                let at = usize::from(*len);
                let end = at + s.len();
                if end <= INLINE {
                    bytes[at..end].copy_from_slice(s.as_bytes());
                    *len = end as u8;
                } else {
                    let mut heap = String::with_capacity(end);
                    heap.push_str(std::str::from_utf8(&bytes[..at]).unwrap_or_default());
                    heap.push_str(s);
                    self.0 = Repr::Heap(heap);
                }
            }
            Repr::Heap(h) => h.push_str(s),
        }
    }

    pub fn push(&mut self, c: char) {
        self.push_str(c.encode_utf8(&mut [0; 4]));
    }

    pub fn into_string(self) -> String {
        match self.0 {
            Repr::Heap(s) => s,
            inline => SmallString(inline).as_str().to_string(),
        }
    }
}

impl Default for SmallString {
    fn default() -> SmallString {
        SmallString::new()
    }
}

impl Deref for SmallString {
    type Target = str;

    #[inline]
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for SmallString {
    fn as_ref(&self) -> &str {
        self
    }
}

impl Borrow<str> for SmallString {
    fn borrow(&self) -> &str {
        self
    }
}

impl From<&str> for SmallString {
    fn from(s: &str) -> SmallString {
        let mut out = SmallString::new();
        out.push_str(s);
        out
    }
}

/// Kept in the `String`'s memory, short or not: it's allocated already.
impl From<String> for SmallString {
    fn from(s: String) -> SmallString {
        SmallString(Repr::Heap(s))
    }
}

impl fmt::Write for SmallString {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s);
        Ok(())
    }
}

/// Equal when they hold equal text, however they hold it.
impl PartialEq for SmallString {
    #[inline]
    fn eq(&self, other: &SmallString) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl Eq for SmallString {}

impl PartialEq<str> for SmallString {
    #[inline]
    fn eq(&self, other: &str) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl PartialEq<&str> for SmallString {
    #[inline]
    fn eq(&self, other: &&str) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

/// Hashed as its `str` is (the bytes, then 0xff), so a map of them can be read with a `str`.
impl Hash for SmallString {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write(self.as_bytes());
        state.write_u8(0xff);
    }
}

impl fmt::Debug for SmallString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl fmt::Display for SmallString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&**self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::{INLINE, Repr, SmallString};
    use std::fmt::Write;

    #[test]
    fn holds_short_strings_in_place_and_longer_ones_in_a_string() {
        let mut s = SmallString::from("héllo");
        assert!(matches!(s.0, Repr::Inline { len: 6, .. }));
        assert_eq!(s, "héllo");
        s.push(' ');
        s.push_str("wörld");
        assert_eq!(&*s, "héllo wörld");
        assert!(matches!(s.0, Repr::Inline { .. }));
        // Past the room in place, it moves to a String with everything so far.
        s.push_str(" and then some");
        assert!(matches!(s.0, Repr::Heap(_)));
        assert_eq!(&*s, "héllo wörld and then some");
        // Set short again, it keeps the String's memory.
        s.set("ok");
        assert!(matches!(&s.0, Repr::Heap(h) if h.capacity() > INLINE));
        assert_eq!(s, SmallString::from("ok"));
        assert_eq!(s.clone().into_string(), "ok");

        let exact = "x".repeat(INLINE);
        let e = SmallString::from(exact.as_str());
        assert!(matches!(e.0, Repr::Inline { .. }));
        assert_eq!(e.into_string(), exact);

        let mut w = SmallString::default();
        write!(w, "{} items", 12).unwrap();
        assert_eq!(w.to_string(), "12 items");
        assert_eq!(format!("{w:?}"), "\"12 items\"");
        assert!(SmallString::new().is_empty());
    }

    #[test]
    fn bytes_length_hash_and_copies_agree_with_the_str() {
        use std::hash::{BuildHasher, RandomState};
        let state = RandomState::new();
        for text in ["", "12.50", "héllo wörld", "a label longer than fits in place"] {
            let s = SmallString::from(text);
            assert_eq!(s.as_bytes(), text.as_bytes());
            assert_eq!(s.len(), text.len());
            assert_eq!(s.is_empty(), text.is_empty());
            assert_eq!(state.hash_one(&s), state.hash_one(text));
            assert!(s == *text && s == text);
            for start in ["", "ab", "x".repeat(INLINE).as_str()] {
                let mut joined = SmallString::from(start);
                joined.push_small(&s);
                assert_eq!(&*joined, format!("{start}{text}"));
            }
        }
    }
}
