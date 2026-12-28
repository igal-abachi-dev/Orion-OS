//! Atomic page runs. The bootstrap API uses one word. The supervisor
//! metadata arena claims across words within its mapped prefix.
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

impl<const WORDS: usize> PageRuns<WORDS> {
    fn masks(start: usize, length: usize) -> impl Iterator<Item = (usize, u64)> {
        let end = start + length;
        (start / 64..end.div_ceil(64)).map(move |i| {
            let lo = start.saturating_sub(i * 64);
            let hi = (end - i * 64).min(64);
            (i, (u64::MAX << lo) & (u64::MAX >> (64 - hi)))
        })
    }
    /// First fit within the published, frame-backed prefix. Acquire the
    /// run in ascending word order and unwind only our successful claims.
    pub fn claim(&self, pages: usize, limit: usize) -> Option<usize> {
        if limit > WORDS * 64 || pages == 0 || pages > limit {
            return None;
        }
        let mut start = 0;
        'search: while start <= limit - pages {
            let mut owned = 0;
            for (i, mask) in Self::masks(start, pages) {
                let word = &self.0[i];
                let mut current = word.load(Ordering::Relaxed);
                loop {
                    let busy = current & mask;
                    if busy != 0 {
                        if owned != 0 {
                            self.return_run(start, owned);
                        }
                        start = i * 64 + 64 - busy.leading_zeros() as usize;
                        // Skip the occupied prefix of a full word in one step.
                        if current == u64::MAX {
                            start = (i + 1) * 64;
                        }
                        continue 'search;
                    }
                    match word.compare_exchange(
                        current,
                        current | mask,
                        Ordering::Acquire,
                        Ordering::Relaxed,
                    ) {
                        Ok(_) => break,
                        Err(n) => current = n,
                    }
                }
                owned += mask.count_ones() as usize;
            }
            return Some(start);
        }
        None
    }
    pub fn return_run(&self, start: usize, pages: usize) {
        if pages == 0 || start.checked_add(pages).is_none_or(|end| end > WORDS * 64) {
            return;
        }
        for (i, mask) in Self::masks(start, pages) {
            self.0[i].fetch_and(!mask, Ordering::Release);
        }
    }
    /// Diagnostic snapshot of occupied frames and largest free run.
    pub fn occupancy(&self, limit: usize) -> (usize, usize) {
        let (mut live, mut largest, mut span) = (0, 0, 0);
        for i in 0..limit.min(WORDS * 64) {
            if self.0[i / 64].load(Ordering::Relaxed) & (1 << (i % 64)) == 0 {
                span += 1;
                largest = largest.max(span);
            } else {
                live += 1;
                span = 0;
            }
        }
        (live, largest)
    }
}
