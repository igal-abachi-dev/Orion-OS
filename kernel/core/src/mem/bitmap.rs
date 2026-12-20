use crate::hal::{Frame, PAGE_BYTES};
use quartz_abi::Error;

/// Two fixed bit planes. A zero in eligible permanently protects an
/// unavailable frame. A set bit in free is always a subset of eligible.
pub struct Bitmap<'a> {
    eligible: &'a [u64],
    free: &'a mut [u64],
    first: usize,
    remaining: u64,
}
impl<'a> Bitmap<'a> {
    pub fn words_for(end_exclusive: u64) -> Result<usize, Error> {
        let rows = end_exclusive.div_ceil(PAGE_BYTES).div_ceil(64);
        usize::try_from(rows * 2).map_err(|_| Error::Invalid)
    }

    /// The caller provides the backing store and its physical base. Validate
    /// every normalized (base, byte length) pair before touching storage.
    pub fn seed(words: &'a mut [u64], storage: Frame, spans: &[(u64, u64)]) -> Result<Self, Error> {
        if words.is_empty() || !words.len().is_multiple_of(2) {
            return Err(Error::Invalid);
        }
        let start = storage.index();
        let pages = (core::mem::size_of_val(words) as u64).div_ceil(PAGE_BYTES);
        let stop = start.checked_add(pages).ok_or(Error::Invalid)?;
        let mut last = 0;
        let mut backed = false;
        for &(base, bytes) in spans {
            if base < last
                || !base.is_multiple_of(PAGE_BYTES)
                || bytes == 0
                || !bytes.is_multiple_of(PAGE_BYTES)
            {
                return Err(Error::Invalid);
            }
            last = base.checked_add(bytes).ok_or(Error::Invalid)?;
            if Self::words_for(last)? > words.len() {
                return Err(Error::Quota);
            }
            if base / PAGE_BYTES <= start && stop <= last / PAGE_BYTES {
                backed = true;
            }
        }
        if !backed {
            return Err(Error::Denied);
        }
        let (eligible, free) = words.split_at_mut(words.len() / 2);
        eligible.fill(0);
        for &(base, bytes) in spans {
            let mut frame = base / PAGE_BYTES;
            let end = frame + bytes / PAGE_BYTES;
            while frame < end {
                let bit = frame % 64;
                let n = (64 - bit).min(end - frame);
                eligible[(frame / 64) as usize] |= (u64::MAX >> (64 - n)) << bit;
                frame += n;
            }
        }
        for frame in start..stop {
            eligible[(frame / 64) as usize] &= !(1 << (frame % 64));
        }
        free.copy_from_slice(eligible);
        let remaining = free.iter().map(|w| u64::from(w.count_ones())).sum();
        Ok(Self {
            eligible,
            free,
            first: 0,
            remaining,
        })
    }
    pub(super) fn plane_words(&self) -> usize {
        self.free.len()
    }
    pub(super) fn allocated(&self, frame: Frame) -> bool {
        let Ok(i) = usize::try_from(frame.index() / 64) else {
            return false;
        };
        let mask = 1u64 << (frame.index() % 64);
        self.eligible
            .get(i)
            .is_some_and(|bits| bits & !self.free[i] & mask != 0)
    }
    pub fn remaining(&self) -> u64 {
        self.remaining
    }
    pub fn allocate(&mut self) -> Result<Frame, Error> {
        while let Some(word) = self.free.get_mut(self.first) {
            if *word == 0 {
                self.first += 1;
                continue;
            }
            let index = self.first as u64 * 64 + u64::from(word.trailing_zeros());
            let result = Frame::from_address(index.checked_mul(PAGE_BYTES).ok_or(Error::Invalid)?)?;
            *word &= *word - 1;
            self.remaining -= 1;
            return Ok(result);
        }
        Err(Error::Quota)
    }
    pub fn free(&mut self, frame: Frame) -> Result<(), Error> {
        let i = usize::try_from(frame.index() / 64).map_err(|_| Error::Invalid)?;
        let mask = 1u64 << (frame.index() % 64);
        if self.eligible.get(i).ok_or(Error::Invalid)? & mask == 0 {
            return Err(Error::Denied);
        }
        if self.free[i] & mask != 0 {
            return Err(Error::Stale);
        }
        self.free[i] |= mask;
        self.first = self.first.min(i);
        self.remaining += 1;
        Ok(())
    }
}
