//! A list kept in place while it holds at most one item: most texts are one run in one style, and most elements
//! have one class and one attribute, and their lists then cost no allocation of their own.

use std::fmt;
use std::ops::{Deref, DerefMut};

/// A list of `T` that holds one item in place and more in a `Vec`. It reads as a slice.
#[derive(Clone, Default)]
pub enum Few<T> {
    #[default]
    Empty,
    One(T),
    /// More than one item, or none or one in memory kept from when there were more.
    Many(Vec<T>),
}

impl<T> Few<T> {
    /// Empties the list, keeping any memory it has.
    pub fn clear(&mut self) {
        match self {
            Few::Many(v) => v.clear(),
            _ => *self = Few::Empty,
        }
    }

    /// Removes and returns the item at `i`, shifting the rest down.
    ///
    /// # Panics
    ///
    /// If `i` is out of bounds.
    pub fn remove(&mut self, i: usize) -> T {
        match std::mem::take(self) {
            Few::One(item) if i == 0 => item,
            Few::Many(mut v) => {
                let item = v.remove(i);
                *self = Few::Many(v);
                item
            }
            old => panic!("removal index {i} out of bounds of {} items", old.len()),
        }
    }

    /// Keeps only the items `keep` says yes to, in order.
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        match self {
            Few::One(item) if !keep(item) => *self = Few::Empty,
            Few::Many(v) => v.retain(keep),
            _ => {}
        }
    }

    /// Adds `item` at the end, in place: only a second item moves the first.
    #[inline]
    pub fn push(&mut self, item: T) {
        match self {
            Few::Empty => *self = Few::One(item),
            Few::Many(v) => v.push(item),
            Few::One(_) => {
                if let Few::One(first) = std::mem::take(self) {
                    *self = Few::Many(vec![first, item]);
                }
            }
        }
    }
}

impl<T: Clone> Few<T> {
    pub fn extend_from_slice(&mut self, items: &[T]) {
        match (&mut *self, items) {
            (_, []) => return,
            (Few::Many(v), _) => return v.extend_from_slice(items),
            (Few::Empty, [one]) => return *self = Few::One(one.clone()),
            _ => {}
        }
        let old = std::mem::take(self);
        let mut v = Vec::with_capacity(old.len() + items.len());
        v.extend_from_slice(&old);
        v.extend_from_slice(items);
        *self = Few::Many(v);
    }
}

impl<T> Deref for Few<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        match self {
            Few::Empty => &[],
            Few::One(item) => std::slice::from_ref(item),
            Few::Many(v) => v,
        }
    }
}

impl<T> DerefMut for Few<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        match self {
            Few::Empty => &mut [],
            Few::One(item) => std::slice::from_mut(item),
            Few::Many(v) => v,
        }
    }
}

/// Equal when they hold equal items, however they hold them.
impl<T: PartialEq> PartialEq for Few<T> {
    fn eq(&self, other: &Few<T>) -> bool {
        **self == **other
    }
}

impl<T: fmt::Debug> fmt::Debug for Few<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a, T> IntoIterator for &'a Few<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut Few<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<T> Extend<T> for Few<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, items: I) {
        if let Few::Many(v) = self {
            v.extend(items);
        } else {
            for item in items {
                self.push(item);
            }
        }
    }
}

impl<T> FromIterator<T> for Few<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        let mut f = Few::Empty;
        f.extend(items);
        f
    }
}

impl<T> From<Vec<T>> for Few<T> {
    fn from(v: Vec<T>) -> Self {
        Few::Many(v)
    }
}

#[cfg(test)]
mod tests {
    use super::Few;

    #[test]
    fn holds_one_in_place_and_more_in_a_vec() {
        let mut f = Few::default();
        assert!(f.is_empty());
        f.push(1);
        assert!(matches!(f, Few::One(1)));
        f.push(2);
        f.push(3);
        assert_eq!(&*f, &[1, 2, 3]);
        // Cleared, it keeps its memory: one item then goes in the Vec it has.
        f.clear();
        f.push(4);
        assert!(matches!(&f, Few::Many(v) if v.capacity() >= 3));
        assert_eq!(f, Few::One(4));
        f[0] = 5;
        assert_eq!(&*f, &[5]);

        let mut g = Few::default();
        g.extend_from_slice(&[7]);
        assert!(matches!(g, Few::One(7)));
        g.extend_from_slice(&[8, 9]);
        assert_eq!(&*g, &[7, 8, 9]);
        let mut h = Few::default();
        h.extend_from_slice(&[]);
        assert!(matches!(h, Few::Empty));
        h.extend_from_slice(&[1, 2]);
        assert_eq!(&*h, &[1, 2]);
        assert_eq!(format!("{h:?}"), "[1, 2]");

        let mut e = Few::default();
        e.extend([6]);
        assert!(matches!(e, Few::One(6)));
        e.extend([7, 8]);
        assert_eq!(&*e, &[6, 7, 8]);
        e.clear();
        e.extend(std::iter::empty());
        assert!(e.is_empty());

        let mut r: Few<i32> = [1].into_iter().collect();
        assert!(matches!(r, Few::One(1)));
        r.retain(|&x| x != 2);
        assert!(matches!(r, Few::One(1)));
        r.retain(|&x| x != 1);
        assert!(r.is_empty());
        let mut r: Few<i32> = [1, 2, 3].into_iter().collect();
        r.retain(|&x| x != 2);
        assert_eq!(&*r, &[1, 3]);
        assert_eq!(r.remove(0), 1);
        assert_eq!(&*r, &[3]);
        let mut o = Few::One(9);
        assert_eq!(o.remove(0), 9);
        assert!(o.is_empty());
    }
}
