//! Scratch vectors kept between layouts, per thread: a layout takes one, fills it, and gives it back when it's
//! done, so once a pool holds a vector for each level of a tree's nesting, laying the tree out again allocates
//! nothing.
use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::thread::LocalKey;

/// Spare vectors of one type, empty, keeping their capacity.
pub(crate) struct Pool<T>(RefCell<Vec<Vec<T>>>);

/// The most room a pool keeps in one vector, in bytes. A thread's pools outlive every tree laid out on it, so a
/// vector a container of thousands of children grew is let go of rather than held for good: laying that
/// container out again makes it once more, which costs little beside laying out its children.
const KEPT_BYTES: usize = 256 * 1024;

impl<T> Pool<T> {
    /// An empty pool, for a `thread_local!`.
    pub(crate) const fn new() -> Self {
        Self(RefCell::new(Vec::new()))
    }

    /// A spare vector, or a new one (which allocates only as it's filled).
    pub(crate) fn take(&self) -> Vec<T> {
        self.0.borrow_mut().pop().unwrap_or_default()
    }

    /// Keeps `vec`'s buffer for the next [`take`](Self::take).
    pub(crate) fn give(&self, mut vec: Vec<T>) {
        vec.clear();
        if vec.capacity() > 0 && vec.capacity().saturating_mul(size_of::<T>()) <= KEPT_BYTES {
            self.0.borrow_mut().push(vec);
        }
    }
}

/// Gives `vec` back to `pool`, unless the thread is shutting down and its pools are gone.
pub(crate) fn give_back<T: 'static>(pool: &'static LocalKey<Pool<T>>, vec: Vec<T>) {
    // An error only means the pool was dropped with its thread; the vector is freed instead.
    let _ = pool.try_with(|p| p.give(vec));
}

/// A vector from a [`Pool`], given back when dropped.
pub(crate) struct Scratch<T: 'static> {
    /// The vector, empty when taken.
    vec: Vec<T>,
    /// Where it goes back to.
    pool: &'static LocalKey<Pool<T>>,
}

impl<T: 'static> Scratch<T> {
    /// An empty vector from `pool`.
    pub(crate) fn take(pool: &'static LocalKey<Pool<T>>) -> Self {
        Self {
            vec: pool.with(Pool::take),
            pool,
        }
    }
}

impl<T: 'static> Drop for Scratch<T> {
    fn drop(&mut self) {
        give_back(self.pool, std::mem::take(&mut self.vec));
    }
}

impl<T: 'static> Deref for Scratch<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.vec
    }
}

impl<T: 'static> DerefMut for Scratch<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        &mut self.vec
    }
}

#[cfg(test)]
mod tests {
    use super::{Pool, Scratch};

    thread_local! { static NUMBERS: Pool<u32> = const { Pool::new() }; }

    #[test]
    fn a_vector_given_back_is_taken_again_with_its_buffer() {
        let mut a = Scratch::take(&NUMBERS);
        a.extend(0..100);
        let ptr = a.as_ptr();
        // Nested layouts each take their own.
        let mut b = Scratch::take(&NUMBERS);
        b.push(1);
        assert_ne!(b.as_ptr(), ptr);
        drop(b);
        drop(a);
        let c = Scratch::take(&NUMBERS);
        assert!(c.is_empty());
        assert_eq!(c.as_ptr(), ptr, "the last given back is the first taken");
        assert!(c.capacity() >= 100);
    }

    #[test]
    fn a_vector_too_big_to_keep_is_let_go_of() {
        let mut a = Scratch::take(&NUMBERS);
        a.resize(super::KEPT_BYTES / size_of::<u32>() + 1, 0);
        drop(a);
        let b = Scratch::take(&NUMBERS);
        assert_eq!(b.capacity(), 0, "nothing kept");
        drop(b);
        // One that fits is kept.
        let mut c = Scratch::take(&NUMBERS);
        c.resize(super::KEPT_BYTES / size_of::<u32>(), 0);
        let ptr = c.as_ptr();
        drop(c);
        assert_eq!(Scratch::take(&NUMBERS).as_ptr(), ptr);
    }
}
