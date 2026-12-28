//! The library's allocator: large blocks are kept when freed and handed out again instead of going back to the system.
//! Copied from the phone app (MagiTranslator rtranslator-native/src/keep_alloc.rs, magi.578). On Windows, blocks above
//! about 512 KB come from VirtualAlloc and go back at every free, so the next one faults in page by page too.
//! `MAGI_NO_KEEP=1` turns it off (to compare; read by the speed check and at runtime start).
//!
//! The operators of a model write their outputs into new memory at every step. Android gives a large freed block back to
//! the kernel, and the next one arrives page by page, each page a fault: on a Pixel 10 (12-28, examples/scale_bench)
//! writing 1 MB blocks went 15 times slower into new memory than into kept memory (5 against 77 GB/s on one thread), and
//! more threads did not help, as the faults of one process wait for each other.
//!
//! Blocks of MIN to MAX bytes are rounded up to a size class (at most a quarter more) and kept in one list per class,
//! up to LIMIT bytes in all; everything else goes straight to the system. The kept memory is given back by `trim`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

/// below this the system's allocator keeps blocks itself
const MIN: usize = 32 << 10;
const MAX: usize = 32 << 20;
/// most memory kept while nobody uses it
const LIMIT: usize = 96 << 20;
const ALIGN: usize = 64;
/// four classes per doubling, MIN to MAX
const CLASSES: usize = 4 * (MAX.ilog2() - MIN.ilog2()) as usize + 1;

/// a freed block's first word points to the next free block of its class
struct Free(*mut u8);
unsafe impl Send for Free {}

pub struct KeepAlloc {
    lists: [Mutex<Free>; CLASSES],
    kept: AtomicUsize,
    on: AtomicBool,
}

/// The class of a size and the bytes of its blocks; None: not kept.
fn class(size: usize, align: usize) -> Option<(usize, usize)> {
    if !(MIN..=MAX).contains(&size) || align > ALIGN {
        return None;
    }
    let low = size.ilog2();
    let step = (1usize << low) / 4;
    let above = (size - (1 << low)).div_ceil(step); // 4: the next power of two, whose own class it is
    Some((
        4 * (low - MIN.ilog2()) as usize + above,
        (1 << low) + above * step,
    ))
}

fn layout(bytes: usize) -> Layout {
    unsafe { Layout::from_size_align_unchecked(bytes, ALIGN) }
}

impl KeepAlloc {
    pub const fn new() -> KeepAlloc {
        KeepAlloc {
            lists: [const { Mutex::new(Free(null_mut())) }; CLASSES],
            kept: AtomicUsize::new(0),
            on: AtomicBool::new(true),
        }
    }

    fn take(&self, c: usize, bytes: usize) -> *mut u8 {
        let mut l = self.lists[c].lock().unwrap_or_else(|e| e.into_inner());
        let p = l.0;
        if !p.is_null() {
            l.0 = unsafe { *(p as *mut *mut u8) };
            self.kept.fetch_sub(bytes, Ordering::Relaxed);
        }
        p
    }

    /// Bytes kept now.
    pub fn kept(&self) -> usize {
        self.kept.load(Ordering::Relaxed)
    }

    /// Off: freed blocks go to the system as without this allocator (to compare the two).
    pub fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        if !on {
            self.trim();
        }
    }

    /// Gives every kept block back to the system.
    pub fn trim(&self) {
        let mut size = MIN;
        for c in 0..CLASSES {
            let (_, bytes) = class(size, 1).expect("a class");
            loop {
                let p = self.take(c, bytes);
                if p.is_null() {
                    break;
                }
                unsafe {
                    System.dealloc(p, layout(bytes));
                }
            }
            size = bytes + 1;
        }
    }
}

impl Default for KeepAlloc {
    fn default() -> Self {
        Self::new()
    }
}

unsafe impl GlobalAlloc for KeepAlloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let Some((c, bytes)) = class(l.size(), l.align()) else {
            return System.alloc(l);
        };
        let p = self.take(c, bytes);
        if p.is_null() {
            System.alloc(layout(bytes))
        } else {
            p
        }
    }

    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let Some((c, bytes)) = class(l.size(), l.align()) else {
            return System.alloc_zeroed(l);
        };
        let p = self.take(c, bytes);
        if p.is_null() {
            return System.alloc_zeroed(layout(bytes));
        }
        p.write_bytes(0, l.size());
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let Some((c, bytes)) = class(l.size(), l.align()) else {
            return System.dealloc(p, l);
        };
        if !self.on.load(Ordering::Relaxed)
            || self.kept.fetch_add(bytes, Ordering::Relaxed) + bytes > LIMIT
        {
            if self.on.load(Ordering::Relaxed) {
                self.kept.fetch_sub(bytes, Ordering::Relaxed);
            }
            return System.dealloc(p, layout(bytes));
        }
        let mut list = self.lists[c].lock().unwrap_or_else(|e| e.into_inner());
        *(p as *mut *mut u8) = list.0;
        list.0 = p;
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        let new = Layout::from_size_align_unchecked(size, l.align());
        match (class(l.size(), l.align()), class(size, l.align())) {
            (None, None) => return System.realloc(p, l, size),
            (Some(a), Some(b)) if a == b => return p,
            _ => {}
        }
        let q = self.alloc(new);
        if !q.is_null() {
            std::ptr::copy_nonoverlapping(p, q, l.size().min(size));
            self.dealloc(p, l);
        }
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_hold_their_sizes_and_waste_a_quarter_at_most() {
        let mut last = (0, 0);
        for size in (MIN..=MAX)
            .step_by(4093)
            .chain([MIN, MAX, MIN + 1, 1 << 20, (1 << 20) + 1])
        {
            let (c, bytes) = class(size, 8).unwrap();
            assert!(
                c < CLASSES && bytes >= size && bytes <= size + size / 4,
                "{size}: {c} {bytes}"
            );
            assert_eq!(
                class(bytes, 8),
                Some((c, bytes)),
                "a block's size is of its own class"
            );
            if size > last.0 {
                assert!(c >= last.1);
                last = (size, c);
            }
        }
        assert_eq!(class(MAX, 8).unwrap().0, CLASSES - 1);
        assert_eq!(
            (class(MIN - 1, 8), class(MAX + 1, 8), class(MIN, 4096)),
            (None, None, None)
        );
    }

    #[test]
    fn a_freed_block_comes_back_zeroed_when_asked_and_trim_empties() {
        let k = KeepAlloc::new();
        let l = Layout::from_size_align(100_000, 8).unwrap();
        unsafe {
            let p = k.alloc(l);
            p.write_bytes(7, 100_000);
            k.dealloc(p, l);
            assert!(k.kept() >= 100_000);
            let q = k.alloc_zeroed(l);
            assert_eq!((q, k.kept()), (p, 0), "the same block");
            assert!(std::slice::from_raw_parts(q, 100_000)
                .iter()
                .all(|&b| b == 0));
            q.write_bytes(9, 100_000);
            let r = k.realloc(q, l, 5_000_000);
            assert!(std::slice::from_raw_parts(r, 100_000)
                .iter()
                .all(|&b| b == 9));
            let small = k.realloc(r, Layout::from_size_align(5_000_000, 8).unwrap(), 50);
            assert!(std::slice::from_raw_parts(small, 50)
                .iter()
                .all(|&b| b == 9));
            k.dealloc(small, Layout::from_size_align(50, 8).unwrap());
        }
        assert!(k.kept() > 5_000_000);
        k.trim();
        assert_eq!(k.kept(), 0);
    }

    #[test]
    fn many_threads_never_share_a_block_and_the_limit_holds() {
        let k = KeepAlloc::new();
        std::thread::scope(|s| {
            for t in 1..=8u8 {
                let k = &k;
                s.spawn(move || {
                    let mut held: Vec<(*mut u8, Layout, u8)> = vec![];
                    let mut x = t as usize * 7919;
                    for i in 0..3000usize {
                        x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
                        if held.len() > 6 || (x >> 40).is_multiple_of(3) {
                            if let Some((p, l, v)) = held.pop() {
                                unsafe {
                                    for at in [0, l.size() / 2, l.size() - 1] {
                                        assert_eq!(*p.add(at), v, "written by another thread");
                                    }
                                    k.dealloc(p, l);
                                }
                            }
                            continue;
                        }
                        let l = Layout::from_size_align(1000 + (x >> 33) % 2_000_000, 8).unwrap();
                        let v = t.wrapping_mul(31).wrapping_add(i as u8);
                        unsafe {
                            let p = k.alloc(l);
                            for at in [0, l.size() / 2, l.size() - 1] {
                                *p.add(at) = v;
                            }
                            held.push((p, l, v));
                        }
                    }
                    for (p, l, _) in held {
                        unsafe { k.dealloc(p, l) }
                    }
                });
            }
        });
        assert!(k.kept() <= LIMIT);
        k.trim();
        assert_eq!(k.kept(), 0);
    }
}

/// The allocator of every program that links this library.
#[global_allocator]
pub static KEEP: KeepAlloc = KeepAlloc::new();

/// `MAGI_NO_KEEP=1` turns keeping off; returns whether it is on.
pub fn from_env() -> bool {
    let on = std::env::var_os("MAGI_NO_KEEP").is_none_or(|v| v != "1");
    KEEP.set_on(on);
    on
}
