//! Sprig's work on several threads.
//!
//! [`Jobs`] runs a batch of tasks and returns once every one has, so the tasks borrow what's on the caller's
//! stack and nothing on Sprig's side needs `unsafe`. Sprig splits only work big enough to be worth the threads'
//! time (a frame where a thousand numbers change, a page's first layout); smaller work runs on the calling thread.
//! A host with a job system of its own (an engine's) implements [`Jobs`] over it and gives it to the document as a
//! [`Pool`]; one that wants Sprig on its one thread gives it [`Pool::serial`].

use std::fmt;
use std::ops::Deref;
use std::sync::{Arc, Mutex, PoisonError};

use smallvec::SmallVec;

/// Runs batches of tasks on several threads.
pub trait Jobs: Send + Sync {
    /// How many tasks it runs at once: how many ways work is worth splitting.
    fn threads(&self) -> usize;

    /// Runs `task(i)` for every `i` in `0..count`, each once, on whatever threads it has (the calling one
    /// among them, if it likes), and returns once all have. A task that panics makes this panic, once every
    /// task has finished or panicked.
    fn run(&self, count: usize, task: &(dyn Fn(usize) + Sync));
}

/// Every task on the calling thread, one after another.
#[derive(Clone, Copy, Debug, Default)]
pub struct Serial;

impl Jobs for Serial {
    fn threads(&self) -> usize {
        1
    }

    fn run(&self, count: usize, task: &(dyn Fn(usize) + Sync)) {
        for i in 0..count {
            task(i);
        }
    }
}

/// Each task on a thread of its own, started for the batch and joined before [`Jobs::run`] returns: for a host
/// with no pool to give, and for tests, where it runs tasks truly side by side.
#[derive(Clone, Copy, Debug)]
pub struct Scoped(pub usize);

impl Jobs for Scoped {
    fn threads(&self) -> usize {
        self.0
    }

    fn run(&self, count: usize, task: &(dyn Fn(usize) + Sync)) {
        std::thread::scope(|s| {
            for i in 0..count {
                s.spawn(move || task(i));
            }
        });
    }
}

/// Tasks on rayon's global thread pool.
#[cfg(feature = "rayon")]
#[derive(Clone, Copy, Debug, Default)]
pub struct Rayon;

#[cfg(feature = "rayon")]
impl Jobs for Rayon {
    fn threads(&self) -> usize {
        rayon::current_num_threads()
    }

    fn run(&self, count: usize, task: &(dyn Fn(usize) + Sync)) {
        use rayon::prelude::*;
        (0..count).into_par_iter().with_max_len(1).for_each(task);
    }
}

/// The [`Jobs`] a document splits its work with, shared: rayon's global pool by default when the `rayon`
/// feature is on, the calling thread alone otherwise.
#[derive(Clone)]
pub struct Pool(Arc<dyn Jobs>);

impl Pool {
    /// A pool over `jobs`: a host's own job system, say.
    pub fn new(jobs: impl Jobs + 'static) -> Pool {
        Pool(Arc::new(jobs))
    }

    /// Everything on the calling thread.
    pub fn serial() -> Pool {
        Pool::new(Serial)
    }
}

impl Default for Pool {
    fn default() -> Pool {
        #[cfg(feature = "rayon")]
        {
            Pool::new(Rayon)
        }
        #[cfg(not(feature = "rayon"))]
        {
            Pool::serial()
        }
    }
}

impl Deref for Pool {
    type Target = dyn Jobs;

    fn deref(&self) -> &(dyn Jobs + 'static) {
        &*self.0
    }
}

impl fmt::Debug for Pool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pool").field("threads", &self.threads()).finish()
    }
}

/// How many runs [`split`] keeps on the stack.
const RUNS_ON_STACK: usize = 16;

/// A run of [`split`]'s, for the task that takes it: its worker, where it starts, and its items.
type Run<'a, W, T> = Mutex<(&'a mut W, usize, &'a mut [T])>;

/// Splits `items` into runs of at least `least` items, no more runs than `jobs` has threads or there are
/// `workers`, and calls `task(worker, start, run)` for each run with a worker of its own, `start` being the index
/// of the run's first item in `items`. With one run (too few items, or one thread) it's called on the calling
/// thread. Returns how many runs there were.
///
/// # Panics
///
/// If there are no workers, or a task panics.
pub fn split<T: Send, W: Send>(
    jobs: &dyn Jobs,
    items: &mut [T],
    workers: &mut [W],
    least: usize,
    task: impl Fn(&mut W, usize, &mut [T]) + Sync,
) -> usize {
    assert!(!workers.is_empty(), "split needs a worker");
    let runs = jobs.threads().min(workers.len()).min(items.len() / least.max(1)).max(1);
    if runs == 1 {
        task(&mut workers[0], 0, items);
        return 1;
    }
    let size = items.len().div_ceil(runs);
    let slots: SmallVec<[Run<'_, W, T>; RUNS_ON_STACK]> = items
        .chunks_mut(size)
        .zip(workers.iter_mut())
        .enumerate()
        .map(|(i, (run, w))| Mutex::new((w, i * size, run)))
        .collect();
    jobs.run(slots.len(), &|i| {
        let mut slot = slots[i].lock().unwrap_or_else(PoisonError::into_inner);
        let (w, start, run) = &mut *slot;
        task(w, *start, run);
    });
    slots.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doubled(jobs: &dyn Jobs, len: usize, least: usize, workers: usize) -> (Vec<usize>, Vec<usize>, usize) {
        let mut items: Vec<usize> = (0..len).collect();
        let mut seen = vec![0; workers];
        let runs = split(jobs, &mut items, &mut seen, least, |w, start, run| {
            for (k, item) in run.iter_mut().enumerate() {
                assert_eq!(*item, start + k);
                *item *= 2;
                *w += 1;
            }
        });
        (items, seen, runs)
    }

    #[test]
    fn every_item_once_in_its_place() {
        let pool = Pool::default();
        for jobs in [&Serial as &dyn Jobs, &Scoped(4), &Scoped(3), &*pool] {
            for (len, least, workers) in [(0, 8, 4), (5, 8, 4), (100, 8, 4), (101, 1, 3), (64, 16, 8), (7, 1, 1)] {
                let (items, seen, runs) = doubled(jobs, len, least, workers);
                assert_eq!(items, (0..len).map(|i| i * 2).collect::<Vec<_>>());
                assert_eq!(seen.iter().sum::<usize>(), len);
                assert!(runs >= 1 && runs <= workers.min(jobs.threads()).max(1));
                assert!(runs == 1 || len / runs >= least);
            }
        }
    }

    #[test]
    fn few_items_stay_on_the_calling_thread() {
        let caller = std::thread::current().id();
        let mut items = [0u8; 10];
        let runs = split(&Scoped(4), &mut items, &mut [(); 4], 8, |_, _, _| {
            assert_eq!(std::thread::current().id(), caller);
        });
        assert_eq!(runs, 1);
    }

    #[test]
    #[should_panic]
    fn a_task_that_panics_panics_the_caller() {
        let mut items = [0u8; 64];
        split(&Scoped(4), &mut items, &mut [(); 4], 1, |_, start, _| {
            assert!(start != 0, "a task");
        });
    }
}
