//! A circular byte buffer allowing one producer and one consumer thread —
//! port of `ByteQueue.java`.

use std::sync::{Condvar, Mutex};
use std::time::Duration;

struct ByteQueueInner {
    buffer: Vec<u8>,
    head: usize,
    stored: usize,
    open: bool,
}

/// A circular byte queue for one producer and one consumer thread.
pub struct ByteQueue {
    inner: Mutex<ByteQueueInner>,
    condvar: Condvar,
}

impl ByteQueue {
    pub fn new(size: usize) -> Self {
        Self {
            inner: Mutex::new(ByteQueueInner {
                buffer: vec![0; size],
                head: 0,
                stored: 0,
                open: true,
            }),
            condvar: Condvar::new(),
        }
    }

    /// Closes the queue. Blocked readers and writers wake up; reads return
    /// `-1` once the queue drains and writes fail.
    pub fn close(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.open = false;
        self.condvar.notify_all();
    }

    /// Waits until there is something to read or the queue is closed, at most for
    /// `timeout`. Returns `false` if the time is over.
    pub fn wait_readable(&self, timeout: Option<Duration>) -> bool {
        let inner = self.inner.lock().unwrap();
        let is_waiting = |inner: &mut ByteQueueInner| inner.stored == 0 && inner.open;
        match timeout {
            Some(timeout) => {
                let (_inner, result) = self
                    .condvar
                    .wait_timeout_while(inner, timeout, is_waiting)
                    .unwrap();
                !result.timed_out()
            }
            None => {
                let _inner = self.condvar.wait_while(inner, is_waiting).unwrap();
                true
            }
        }
    }

    /// Reads into `buffer`, blocking when `block` is set and the queue is
    /// empty. Returns the number of bytes read, `0` for a non-blocking read
    /// of an empty queue, or `-1` when the queue is closed and drained.
    pub fn read(&self, buffer: &mut [u8], block: bool) -> i32 {
        let mut inner = self.inner.lock().unwrap();

        while inner.stored == 0 && inner.open {
            if block {
                inner = self.condvar.wait(inner).unwrap();
            } else {
                return 0;
            }
        }
        if !inner.open {
            return -1;
        }

        let mut total_read = 0usize;
        let buffer_length = inner.buffer.len();
        let was_full = buffer_length == inner.stored;
        let mut length = buffer.len();
        let mut offset = 0usize;

        while length > 0 && inner.stored > 0 {
            let one_run = usize::min(buffer_length - inner.head, inner.stored);
            let bytes_to_copy = usize::min(length, one_run);
            buffer[offset..offset + bytes_to_copy]
                .copy_from_slice(&inner.buffer[inner.head..inner.head + bytes_to_copy]);
            inner.head += bytes_to_copy;
            if inner.head >= buffer_length {
                inner.head = 0;
            }
            inner.stored -= bytes_to_copy;
            length -= bytes_to_copy;
            offset += bytes_to_copy;
            total_read += bytes_to_copy;
        }

        if was_full {
            self.condvar.notify_one();
        }
        total_read as i32
    }

    /// Attempts to write `buffer[offset..offset + length]` to the queue,
    /// blocking while it is full.
    ///
    /// Returns whether the data was completely written, `false` if the queue
    /// was closed first.
    pub fn write(&self, buffer: &[u8], offset: usize, length: usize) -> bool {
        if length + offset > buffer.len() {
            panic!("length + offset > buffer.length");
        }
        if length == 0 {
            panic!("length <= 0");
        }

        let mut inner = self.inner.lock().unwrap();
        let buffer_length = inner.buffer.len();
        let mut remaining = length;
        let mut offset = offset;

        while remaining > 0 {
            while buffer_length == inner.stored && inner.open {
                inner = self.condvar.wait(inner).unwrap();
            }
            if !inner.open {
                return false;
            }

            let was_empty = inner.stored == 0;
            let mut bytes_to_write_before_waiting =
                usize::min(remaining, buffer_length - inner.stored);
            remaining -= bytes_to_write_before_waiting;

            while bytes_to_write_before_waiting > 0 {
                let mut tail = inner.head + inner.stored;
                let one_run = if tail >= buffer_length {
                    // Buffer: [.............]
                    // ________________H_______T
                    // =>
                    // Buffer: [.............]
                    // ___________T____H
                    tail -= buffer_length;
                    inner.head - tail
                } else {
                    buffer_length - tail
                };
                let bytes_to_copy = usize::min(one_run, bytes_to_write_before_waiting);
                inner.buffer[tail..tail + bytes_to_copy]
                    .copy_from_slice(&buffer[offset..offset + bytes_to_copy]);
                offset += bytes_to_copy;
                bytes_to_write_before_waiting -= bytes_to_copy;
                inner.stored += bytes_to_copy;
            }

            if was_empty {
                self.condvar.notify_one();
            }
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_array_equals(expected: &[u8], actual: &[u8]) {
        assert_eq!(expected.len(), actual.len(), "Difference array length");
        for i in 0..expected.len() {
            assert_eq!(
                expected[i], actual[i],
                "Inequals at index={i}, expected={}, actual={}",
                expected[i], actual[i]
            );
        }
    }

    #[test]
    fn complete_writes() {
        let q = ByteQueue::new(10);
        assert!(q.write(&[1, 2, 3], 0, 3));

        let mut arr = [0u8; 10];
        assert_eq!(3, q.read(&mut arr, true));
        assert_array_equals(&[1, 2, 3], &arr[..3]);

        assert!(q.write(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10], 0, 10));
        assert_eq!(10, q.read(&mut arr, true));
        assert_array_equals(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10], &arr);
    }

    #[test]
    fn queue_wraparound() {
        let q = ByteQueue::new(10);

        let original = [1u8, 2, 3, 4, 5, 6];
        let mut read_array = [0u8; 6];
        for _ in 0..20 {
            q.write(&original, 0, original.len());
            assert_eq!(original.len() as i32, q.read(&mut read_array, true));
            assert_array_equals(&original, &read_array);
        }
    }

    #[test]
    fn write_notes_closing() {
        let q = ByteQueue::new(10);
        q.close();
        assert!(!q.write(&[1, 2, 3], 0, 3));
    }

    #[test]
    fn wait_readable() {
        let q = ByteQueue::new(10);
        assert!(!q.wait_readable(Some(Duration::from_millis(1))));
        std::thread::scope(|scope| {
            scope.spawn(|| q.write(&[1], 0, 1));
            assert!(q.wait_readable(None));
        });
        assert_eq!(1, q.read(&mut [0], false));
        std::thread::scope(|scope| {
            scope.spawn(|| q.close());
            assert!(q.wait_readable(None));
        });
        assert_eq!(-1, q.read(&mut [0], false));
    }

    #[test]
    fn read_non_blocking() {
        let q = ByteQueue::new(10);
        let mut arr = [0u8; 128];
        assert_eq!(0, q.read(&mut arr, false));
    }
}
