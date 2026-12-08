//! A short list of plain values kept in place: an element's classes, most often one to three, cost no allocation of
//! their own.

use std::fmt;
use std::ops::{Deref, DerefMut};

/// A list of up to `N` copyable items in place, and more in a `Vec`. It reads as a slice.
///
/// The items past the list's length in place are copies of one of its items, standing in for none: only `Copy`
/// items, which are just their bytes, are kept so.
#[derive(Clone, Default)]
pub enum Packed<T: Copy, const N: usize> {
    #[default]
    Empty,
    /// From 1 to `N` items: the first `len` of the array.
    In(u8, [T; N]),
    /// More than `N` items, or fewer in memory kept from when there were more.
    Many(Vec<T>),
}

impl<T: Copy, const N: usize> Packed<T, N> {
    /// Empties the list, keeping any memory it has.
    pub fn clear(&mut self) {
        match self {
            Packed::Many(v) => v.clear(),
            _ => *self = Packed::Empty,
        }
    }

    /// Adds `item` at the end, in place while there's room: only the item past `N` moves them to a `Vec`.
    #[inline]
    pub fn push(&mut self, item: T) {
        match self {
            Packed::Empty => *self = Packed::In(1, [item; N]),
            Packed::In(len, items) if usize::from(*len) < N => {
                items[usize::from(*len)] = item;
                *len += 1;
            }
            Packed::In(_, items) => {
                let mut v = Vec::with_capacity(N * 2);
                v.extend_from_slice(items);
                v.push(item);
                *self = Packed::Many(v);
            }
            Packed::Many(v) => v.push(item),
        }
    }

    /// Removes and returns the item at `i`, shifting the rest down.
    ///
    /// # Panics
    ///
    /// If `i` is out of bounds.
    pub fn remove(&mut self, i: usize) -> T {
        let len = self.len();
        assert!(i < len, "removal index {i} out of bounds of {len} items");
        match self {
            Packed::Many(v) => v.remove(i),
            Packed::In(n, items) => {
                let item = items[i];
                items.copy_within(i + 1..len, i);
                *n -= 1;
                if *n == 0 {
                    *self = Packed::Empty;
                }
                item
            }
            Packed::Empty => unreachable!("an empty list has no items to remove"),
        }
    }

    /// Keeps only the items `keep` says yes to, in order.
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        match self {
            Packed::Empty => {}
            Packed::Many(v) => v.retain(keep),
            Packed::In(n, items) => {
                let mut kept = 0;
                for i in 0..usize::from(*n) {
                    if keep(&items[i]) {
                        items[kept] = items[i];
                        kept += 1;
                    }
                }
                if kept == 0 {
                    *self = Packed::Empty;
                } else {
                    *n = kept as u8;
                }
            }
        }
    }
}

impl<T: Copy, const N: usize> Deref for Packed<T, N> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        match self {
            Packed::Empty => &[],
            Packed::In(len, items) => &items[..usize::from(*len)],
            Packed::Many(v) => v,
        }
    }
}

impl<T: Copy, const N: usize> DerefMut for Packed<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        match self {
            Packed::Empty => &mut [],
            Packed::In(len, items) => &mut items[..usize::from(*len)],
            Packed::Many(v) => v,
        }
    }
}

/// Equal when they hold equal items, however they hold them.
impl<T: Copy + PartialEq, const N: usize> PartialEq for Packed<T, N> {
    fn eq(&self, other: &Packed<T, N>) -> bool {
        **self == **other
    }
}

impl<T: Copy + Eq, const N: usize> Eq for Packed<T, N> {}

impl<T: Copy + fmt::Debug, const N: usize> fmt::Debug for Packed<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a, T: Copy, const N: usize> IntoIterator for &'a Packed<T, N> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T: Copy, const N: usize> IntoIterator for &'a mut Packed<T, N> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<T: Copy, const N: usize> Extend<T> for Packed<T, N> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, items: I) {
        for item in items {
            self.push(item);
        }
    }
}

impl<T: Copy, const N: usize> FromIterator<T> for Packed<T, N> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        let mut p = Packed::Empty;
        p.extend(items);
        p
    }
}

#[cfg(test)]
mod tests {
    use super::Packed;

    #[test]
    fn holds_up_to_n_in_place_and_more_in_a_vec() {
        let mut p: Packed<u32, 3> = Packed::default();
        assert!(p.is_empty());
        p.push(1);
        p.push(2);
        p.push(3);
        assert!(matches!(p, Packed::In(3, _)));
        assert_eq!(&*p, &[1, 2, 3]);
        p.push(4);
        assert!(matches!(&p, Packed::Many(v) if v.capacity() >= 6));
        assert_eq!(&*p, &[1, 2, 3, 4]);
        // Cleared, it keeps its memory.
        p.clear();
        p.push(5);
        assert!(matches!(&p, Packed::Many(v) if v.capacity() >= 6));
        assert_eq!(p, [5].into_iter().collect::<Packed<u32, 3>>());
        p[0] = 6;
        assert_eq!(&*p, &[6]);
        assert_eq!(format!("{p:?}"), "[6]");
    }

    #[test]
    fn removes_and_retains_in_place() {
        let mut p: Packed<u32, 4> = [1, 2, 3, 4].into_iter().collect();
        assert!(matches!(p, Packed::In(4, _)));
        p.retain(|&x| x % 2 == 0);
        assert_eq!(&*p, &[2, 4]);
        assert_eq!(p.remove(0), 2);
        assert_eq!(&*p, &[4]);
        p.push(7);
        assert_eq!(&*p, &[4, 7]);
        assert_eq!(p.remove(1), 7);
        assert_eq!(p.remove(0), 4);
        assert!(matches!(p, Packed::Empty));
        p.push(1);
        p.retain(|_| false);
        assert!(matches!(p, Packed::Empty));

        let mut m: Packed<u32, 1> = [1, 2, 3].into_iter().collect();
        assert!(matches!(m, Packed::Many(_)));
        m.retain(|&x| x != 2);
        assert_eq!(m.remove(0), 1);
        assert_eq!(&*m, &[3]);
    }

    #[test]
    #[should_panic(expected = "out of bounds")]
    fn removing_past_the_end_panics() {
        let mut p: Packed<u32, 2> = [1].into_iter().collect();
        p.remove(1);
    }
}
