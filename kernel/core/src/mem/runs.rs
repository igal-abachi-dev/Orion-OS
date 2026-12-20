//! Fixed bootstrap metadata pool. A run stays in one atomic word. Backing
//! VMOs and page tables continue to draw from the separate physical pool.
use core::sync::atomic::{AtomicU64, Ordering};

pub struct PageRuns<const WORDS: usize>([AtomicU64; WORDS]);
impl<const WORDS: usize> Default for PageRuns<WORDS> {
    fn default() -> Self {
        Self::new()
    }
}
impl<const WORDS: usize> PageRuns<WORDS> {
    pub const fn new() -> Self {
        Self([const { AtomicU64::new(0) }; WORDS])
    }
    pub fn take(&self, pages: usize) -> Option<usize> {
        if !(1..=64).contains(&pages) {
            return None;
        }
        let mask = u64::MAX >> (64 - pages);
        for (i, word) in self.0.iter().enumerate() {
            let mut old = word.load(Ordering::Relaxed);
            while let Some(start) = (0..=64 - pages).find(|n| old & (mask << n) == 0) {
                match word.compare_exchange(
                    old,
                    old | (mask << start),
                    Ordering::Acquire,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return Some(i * 64 + start),
                    Err(value) => old = value,
                }
            }
        }
        None
    }
    /// Called with the same start and length as the successful allocation.
    pub fn release(&self, start: usize, pages: usize) {
        let offset = start % 64;
        if !(1..=64 - offset).contains(&pages) {
            return;
        }
        if let Some(word) = self.0.get(start / 64) {
            let mask = (u64::MAX >> (64 - pages)) << offset;
            word.fetch_and(!mask, Ordering::Release);
        }
    }
}
