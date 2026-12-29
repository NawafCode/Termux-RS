//! A mutex that a thread cannot take again while another one waits for it.

use std::sync::{LockResult, Mutex, MutexGuard, PoisonError};

/// The reader thread unlocks the emulator for a moment between two parts of the
/// output. With a plain [`Mutex`] it would nearly always lock it again before a
/// waiting thread is awake, so drawing and touches would wait for all of the output.
pub(crate) struct FairMutex<T> {
    /// Held while waiting for `data`, so whoever comes later waits here.
    next: Mutex<()>,
    data: Mutex<T>,
}

impl<T> FairMutex<T> {
    pub(crate) fn new(data: T) -> Self {
        Self {
            next: Mutex::new(()),
            data: Mutex::new(data),
        }
    }

    pub(crate) fn lock(&self) -> LockResult<MutexGuard<'_, T>> {
        let _next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        self.data.lock()
    }

    /// Whether a thread waits for the data.
    #[cfg(test)]
    pub(crate) fn has_waiter(&self) -> bool {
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
