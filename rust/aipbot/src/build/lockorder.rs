//! A debug-build check of the crew's lock order (TASK-20261212-097, scale design unit #5). `drive.rs` states the order where two locks are held
//! at once: the job first, then `ds`, then the others. With `--workers N` (AIPBOT_WORKERS) the drives of several bots run on several threads,
//! so a thread that takes `job` while it holds `ds`, or `ds` twice, is a deadlock waiting for the wrong timing; on one worker it only shows as a stall.
//!
//! [`DsGuard`] is the guard `Crew::ds()` returns: in a debug build it marks the thread as holding `ds` until it is dropped, and
//! [`before_job`] (called by `Crew::job()`) panics when the thread holds it. In a release build both are free: the guard is the plain mutex guard.
//! No crew lock is held across an await (drive.rs), so a guard is dropped on the thread that took it.

use std::ops::{Deref, DerefMut};
use std::sync::MutexGuard;

#[cfg(debug_assertions)]
thread_local! {
    /// how many `ds` guards this thread holds (0 or 1 when the order is kept)
    static DS_HELD: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The guard of the crew's `ds` lock; in a debug build it records that this thread holds it.
pub struct DsGuard<'a, T: ?Sized>(MutexGuard<'a, T>);

/// `ds` is about to be locked: panics (debug builds) when this thread already holds it (a self-deadlock).
pub fn before_ds() {
    #[cfg(debug_assertions)]
    DS_HELD.with(|c| {
        assert!(
            c.get() == 0,
            "lock order: ds taken while this thread already holds ds (self-deadlock)"
        )
    });
}

/// `job` is about to be locked: panics (debug builds) when this thread holds `ds` (the order is job, then ds).
pub fn before_job() {
    #[cfg(debug_assertions)]
    DS_HELD.with(|c| {
        assert!(
            c.get() == 0,
            "lock order: job taken while this thread holds ds (the order is job, then ds)"
        )
    });
}

impl<'a, T: ?Sized> DsGuard<'a, T> {
    /// Wraps a just-locked `ds` guard.
    pub fn new(g: MutexGuard<'a, T>) -> Self {
        #[cfg(debug_assertions)]
        DS_HELD.with(|c| c.set(c.get() + 1));
        DsGuard(g)
    }
}

#[cfg(debug_assertions)]
impl<T: ?Sized> Drop for DsGuard<'_, T> {
    fn drop(&mut self) {
        DS_HELD.with(|c| c.set(c.get().saturating_sub(1)));
    }
}

impl<T: ?Sized> Deref for DsGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: ?Sized> DerefMut for DsGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn job_then_ds_is_fine_and_ds_is_released() {
        let (j, d) = (Mutex::new(1), Mutex::new(2));
        {
            before_job();
            let _j = j.lock().unwrap();
            before_ds();
            let g = DsGuard::new(d.lock().unwrap());
            assert_eq!(*g, 2);
        }
        before_job(); // ds dropped: the order may start again
    }

    #[test]
    #[cfg(debug_assertions)]
    fn job_while_holding_ds_panics() {
        let d = Mutex::new(0);
        let _g = DsGuard::new(d.lock().unwrap());
        assert!(std::panic::catch_unwind(before_job).is_err());
    }

    #[test]
    #[cfg(debug_assertions)]
    fn ds_twice_panics_and_the_flag_is_per_thread() {
        let d = Mutex::new(0);
        let _g = DsGuard::new(d.lock().unwrap());
        assert!(std::panic::catch_unwind(before_ds).is_err());
        std::thread::spawn(|| {
            before_job();
            before_ds();
        })
        .join()
        .expect("another thread holds no ds");
    }
}
