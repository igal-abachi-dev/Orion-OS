use abi::{Error, PAGE, Result};
use alloc::vec;
use alloc::vec::Vec;

/// Physical page allocator: one bit per page, set = in use.
///
/// Single pages come from the top of memory and contiguous runs from the
/// bottom, which keeps device buffers below 4 GiB where possible.
pub struct Frames {
    map: Vec<u64>,
    /// Every page that is RAM, whether or not it is free. `MEM_PHYS` refuses
    /// to hand these out, so device memory capabilities cannot alias RAM.
    ram: Vec<(u64, u64)>,
    hint: usize,
    total: u64,
    free: u64,
}

impl Frames {
    /// `top` is one past the highest physical address that may be managed.
    pub fn new(top: u64) -> Frames {
        let words = (top / PAGE).div_ceil(64) as usize;
        Frames { map: vec![!0; words], ram: Vec::new(), hint: words, total: 0, free: 0 }
    }

    /// Register a range of RAM; `free` says whether it is available.
    pub fn add_ram(&mut self, base: u64, len: u64, free: bool) {
        let (lo, hi) = (base.div_ceil(PAGE), (base + len) / PAGE);
        if lo >= hi {
            return;
        }
        self.ram.push((lo * PAGE, hi * PAGE));
        if free {
            for p in lo..hi {
                // Never hand out the first 1 MiB: firmware and SMP start-up live there.
                if p >= 256 && self.is_used(p) {
                    self.clear(p);
                    self.total += 1;
                }
            }
        }
    }
    /// True if any byte of the range is RAM.
    pub fn overlaps_ram(&self, base: u64, len: u64) -> bool {
        self.ram.iter().any(|&(lo, hi)| base < hi && base.saturating_add(len) > lo)
    }
    pub fn total(&self) -> u64 {
        self.total
    }
    pub fn available(&self) -> u64 {
        self.free
    }

    fn is_used(&self, p: u64) -> bool {
        self.map.get(p as usize / 64).is_none_or(|w| w & (1 << (p % 64)) != 0)
    }
    fn clear(&mut self, p: u64) {
        self.map[p as usize / 64] &= !(1 << (p % 64));
        self.free += 1;
    }
    fn set(&mut self, p: u64) {
        self.map[p as usize / 64] |= 1 << (p % 64);
        self.free -= 1;
    }

    pub fn alloc(&mut self) -> Result<u64> {
        if self.free == 0 {
            return Err(Error::NoMemory);
        }
        let n = self.map.len();
        for step in 0..n {
            let w = (self.hint + n - 1 - step) % n;
            if self.map[w] != !0 {
                let bit = 63 - (!self.map[w]).leading_zeros() as u64;
                let p = w as u64 * 64 + bit;
                self.set(p);
                self.hint = w + 1;
                return Ok(p * PAGE);
            }
        }
        Err(Error::NoMemory)
    }

    pub fn alloc_contig(&mut self, pages: u64) -> Result<u64> {
        let end = self.map.len() as u64 * 64;
        let (mut start, mut run, mut p) = (0, 0, 256);
        while p < end {
            if run == 0 && p % 64 == 0 && self.map[p as usize / 64] == !0 {
                p += 64;
                continue;
            }
            if self.is_used(p) {
                run = 0;
            } else {
                if run == 0 {
                    start = p;
                }
                run += 1;
                if run == pages {
                    (start..start + pages).for_each(|p| self.set(p));
                    return Ok(start * PAGE);
                }
            }
            p += 1;
        }
        Err(Error::NoMemory)
    }

    pub fn release(&mut self, pa: u64) {
        let p = pa / PAGE;
        debug_assert!(self.is_used(p), "double free of frame {pa:#x}");
        if self.is_used(p) {
            self.clear(p);
            self.hint = self.hint.max(p as usize / 64 + 1);
        }
    }
}
