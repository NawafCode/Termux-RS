//! A mutex that a thread cannot take again while another one waits for it.

use std::sync::{LockResult, Mutex, MutexGuard, PoisonError};

/// A thread with much work, like the one that parses output, unlocks its data for a
/// moment between two parts of the work. With a plain [`Mutex`] it would nearly always
/// lock it again before a waiting thread is awake, and the wait would never end.
pub struct FairMutex<T> {
    /// Held while waiting for `data`, so whoever comes later waits here.
    next: Mutex<()>,
    data: Mutex<T>,
}

impl<T> FairMutex<T> {
    pub fn new(data: T) -> Self {
        Self {
            next: Mutex::new(()),
            data: Mutex::new(data),
        }
    }

    pub fn lock(&self) -> LockResult<MutexGuard<'_, T>> {
        let _next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        self.data.lock()
    }

    /// Whether a thread waits for the data. Only of use in tests, since it can change at
    /// any time.
    #[doc(hidden)]
    pub fn has_waiter(&self) -> bool {
        self.next.try_lock().is_err()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_thread_is_next() {
        let mutex = FairMutex::new("nobody");
        std::thread::scope(|scope| {
            for _ in 0..100 {
                let mut guard = mutex.lock().unwrap();
                *guard = "this thread";
                let waiting = scope.spawn(|| *mutex.lock().unwrap() = "the waiting thread");
                while !mutex.has_waiter() {
                    std::thread::yield_now();
                }
                drop(guard);
                assert_eq!("the waiting thread", *mutex.lock().unwrap());
                waiting.join().unwrap();
            }
        });
    }
}
