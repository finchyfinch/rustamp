//! A single-producer, single-consumer ring buffer of `f32` samples.
//!
//! The decode thread writes, the audio callback reads. Neither ever blocks or
//! allocates, which is what keeps the callback real-time safe.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Inner {
    buf: UnsafeCell<Box<[f32]>>,
    capacity: usize,
    /// Total samples written. Only the producer stores to this.
    write: AtomicUsize,
    /// Total samples read. Only the consumer stores to this.
    read: AtomicUsize,
}

// The producer only touches the region [write, read + capacity) and the
// consumer only touches [read, write), so the two never alias. The atomics
// with acquire/release ordering publish the data written before them.
unsafe impl Send for Inner {}
unsafe impl Sync for Inner {}

/// The writing half. Owned by the decode thread.
pub struct Producer {
    inner: Arc<Inner>,
}

/// The reading half. Owned by the audio callback.
pub struct Consumer {
    inner: Arc<Inner>,
}

/// Create a ring holding `capacity` samples.
pub fn channel(capacity: usize) -> (Producer, Consumer) {
    let capacity = capacity.max(2);
    let inner = Arc::new(Inner {
        buf: UnsafeCell::new(vec![0.0; capacity].into_boxed_slice()),
        capacity,
        write: AtomicUsize::new(0),
        read: AtomicUsize::new(0),
    });
    (
        Producer {
            inner: Arc::clone(&inner),
        },
        Consumer { inner },
    )
}

impl Producer {
    pub fn capacity(&self) -> usize {
        self.inner.capacity
    }

    /// Samples that can be written without overwriting unread data.
    pub fn free(&self) -> usize {
        let write = self.inner.write.load(Ordering::Relaxed);
        let read = self.inner.read.load(Ordering::Acquire);
        self.inner.capacity - write.wrapping_sub(read)
    }

    /// Write as much of `samples` as fits, returning how many were written.
    pub fn push(&mut self, samples: &[f32]) -> usize {
        let n = samples.len().min(self.free());
        if n == 0 {
            return 0;
        }
        let write = self.inner.write.load(Ordering::Relaxed);
        let buf = unsafe { &mut *self.inner.buf.get() };
        let cap = self.inner.capacity;
        let start = write % cap;
        let first = n.min(cap - start);
        buf[start..start + first].copy_from_slice(&samples[..first]);
        if first < n {
            buf[..n - first].copy_from_slice(&samples[first..n]);
        }
        // Release so the consumer's acquire sees the samples above.
        self.inner
            .write
            .store(write.wrapping_add(n), Ordering::Release);
        n
    }

    /// Discard everything currently buffered. Only safe to call when the
    /// consumer is not concurrently reading, i.e. while the stream is paused
    /// or between tracks; used after a seek to drop stale audio.
    pub fn clear(&mut self) {
        let read = self.inner.read.load(Ordering::Acquire);
        self.inner.write.store(read, Ordering::Release);
    }
}

impl Consumer {
    /// Samples available to read.
    pub fn available(&self) -> usize {
        let write = self.inner.write.load(Ordering::Acquire);
        let read = self.inner.read.load(Ordering::Relaxed);
        write.wrapping_sub(read)
    }

    /// Fill `out` from the ring, zeroing any part that could not be filled.
    /// Returns how many samples were real audio rather than padding.
    pub fn pop(&mut self, out: &mut [f32]) -> usize {
        let n = out.len().min(self.available());
        let read = self.inner.read.load(Ordering::Relaxed);
        let buf = unsafe { &*self.inner.buf.get() };
        let cap = self.inner.capacity;
        let start = read % cap;
        let first = n.min(cap - start);
        out[..first].copy_from_slice(&buf[start..start + first]);
        if first < n {
            out[first..n].copy_from_slice(&buf[..n - first]);
        }
        // Underrun: pad with silence rather than repeating stale samples.
        out[n..].fill(0.0);
        self.inner
            .read
            .store(read.wrapping_add(n), Ordering::Release);
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_samples_in_order() {
        let (mut p, mut c) = channel(16);
        assert_eq!(p.push(&[1.0, 2.0, 3.0]), 3);
        let mut out = [0.0; 3];
        assert_eq!(c.pop(&mut out), 3);
        assert_eq!(out, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn push_stops_at_capacity() {
        let (mut p, _c) = channel(4);
        assert_eq!(p.push(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), 4);
        assert_eq!(p.free(), 0);
        assert_eq!(p.push(&[7.0]), 0);
    }

    #[test]
    fn an_underrun_pads_with_silence_not_stale_audio() {
        let (mut p, mut c) = channel(8);
        p.push(&[1.0, 2.0]);
        let mut out = [9.0; 5];
        assert_eq!(c.pop(&mut out), 2, "only two real samples were available");
        assert_eq!(out, [1.0, 2.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn wraps_around_the_end_of_the_buffer() {
        let (mut p, mut c) = channel(4);
        p.push(&[1.0, 2.0, 3.0]);
        let mut out = [0.0; 2];
        c.pop(&mut out);
        assert_eq!(out, [1.0, 2.0]);
        // Writing now straddles the physical end of the buffer.
        assert_eq!(p.push(&[4.0, 5.0, 6.0]), 3);
        let mut out = [0.0; 4];
        assert_eq!(c.pop(&mut out), 4);
        assert_eq!(out, [3.0, 4.0, 5.0, 6.0]);
    }

    #[test]
    fn clear_drops_buffered_audio() {
        let (mut p, mut c) = channel(8);
        p.push(&[1.0, 2.0, 3.0]);
        p.clear();
        assert_eq!(c.available(), 0);
        let mut out = [7.0; 2];
        assert_eq!(c.pop(&mut out), 0);
        assert_eq!(out, [0.0, 0.0]);
    }

    #[test]
    fn survives_a_long_concurrent_run_without_losing_or_reordering() {
        const TOTAL: usize = 200_000;
        let (mut p, mut c) = channel(1024);
        let writer = std::thread::spawn(move || {
            let mut next = 0usize;
            while next < TOTAL {
                let block: Vec<f32> = (next..(next + 97).min(TOTAL)).map(|i| i as f32).collect();
                let mut written = 0;
                while written < block.len() {
                    written += p.push(&block[written..]);
                    if written < block.len() {
                        std::thread::yield_now();
                    }
                }
                next += block.len();
            }
        });

        let mut expected = 0usize;
        let mut buf = [0.0f32; 64];
        while expected < TOTAL {
            let n = c.pop(&mut buf);
            for s in &buf[..n] {
                assert_eq!(*s, expected as f32, "sample {expected} came back wrong");
                expected += 1;
            }
            if n == 0 {
                std::thread::yield_now();
            }
        }
        writer.join().unwrap();
        assert_eq!(expected, TOTAL);
    }
}
