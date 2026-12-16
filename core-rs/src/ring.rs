//! Lock-free single-producer single-consumer ring of f32 samples (No.23).
//! The audio callback (real-time thread) pushes, the VAD thread pops; neither
//! ever blocks. When the ring is full, new samples are dropped.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Shared {
    buf: Box<[UnsafeCell<f32>]>,
    mask: usize,
    write: AtomicUsize,
    read: AtomicUsize,
}

// Each slot is written only by the producer before `write` is published and
// read only by the consumer after it observed that `write`, so the cells are
// never accessed from two threads at once.
unsafe impl Sync for Shared {}
unsafe impl Send for Shared {}

pub struct Producer(Arc<Shared>);
pub struct Consumer(Arc<Shared>);

/// `capacity` is rounded up to a power of two.
pub fn ring(capacity: usize) -> (Producer, Consumer) {
    let cap = capacity.next_power_of_two().max(2);
    let buf = (0..cap)
        .map(|_| UnsafeCell::new(0.0))
        .collect::<Vec<_>>()
        .into_boxed_slice();
    let s = Arc::new(Shared {
        buf,
        mask: cap - 1,
        write: AtomicUsize::new(0),
        read: AtomicUsize::new(0),
    });
    (Producer(s.clone()), Consumer(s))
}

impl Producer {
    /// Pushes as many samples as fit; returns how many were written.
    pub fn push(&mut self, samples: &[f32]) -> usize {
        let s = &self.0;
        let w = s.write.load(Ordering::Relaxed);
        let r = s.read.load(Ordering::Acquire);
        let free = s.buf.len() - (w - r);
        let n = samples.len().min(free);
        for (i, &v) in samples[..n].iter().enumerate() {
            unsafe { *s.buf[(w + i) & s.mask].get() = v };
        }
        s.write.store(w + n, Ordering::Release);
        n
    }
}

impl Consumer {
    /// Moves every available sample to the end of `dst`.
    pub fn pop_into(&mut self, dst: &mut Vec<f32>) -> usize {
        let s = &self.0;
        let r = s.read.load(Ordering::Relaxed);
        let w = s.write.load(Ordering::Acquire);
        let n = w - r;
        dst.reserve(n);
        for i in 0..n {
            dst.push(unsafe { *s.buf[(r + i) & s.mask].get() });
        }
        s.read.store(r + n, Ordering::Release);
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spsc_across_threads_keeps_order() {
        let (mut p, mut c) = ring(1024);
        let total = 200_000usize;
        let prod = std::thread::spawn(move || {
            let mut next = 0usize;
            while next < total {
                let chunk: Vec<f32> = (next..(next + 97).min(total)).map(|v| v as f32).collect();
                let n = p.push(&chunk);
                next += n;
                if n == 0 {
                    std::thread::yield_now();
                }
            }
        });
        let mut got = Vec::with_capacity(total);
        while got.len() < total {
            if c.pop_into(&mut got) == 0 {
                std::thread::yield_now();
            }
        }
        prod.join().unwrap();
        assert!(got.iter().enumerate().all(|(i, &v)| v == i as f32));
    }

    #[test]
    fn full_ring_drops() {
        let (mut p, mut c) = ring(8);
        assert_eq!(p.push(&[1.0; 20]), 8);
        let mut v = Vec::new();
        assert_eq!(c.pop_into(&mut v), 8);
        assert_eq!(p.push(&[2.0; 3]), 3);
    }
}
