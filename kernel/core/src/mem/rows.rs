//! Fallibly allocated, page-sized groups of related records. Page links,
//! budget debit and slots share one allocation. Indices are temporary and
//! valid only until the next trim, under the caller's exclusive borrow.
use super::{Budget, Charge, Cost};
use alloc::vec::Vec;
use core::ops::{Index, IndexMut};
use quartz_abi::Error;

// A zero-or-one Vec supplies stable Rust's fallible, no_std owning link.
type Link<'a, T, const W: usize> = Vec<Block<'a, T, W>>;
struct Block<'a, T, const W: usize> {
    next: Link<'a, T, W>,
    base: usize,
    charge: Charge<'a>,
    slots: [Option<T>; W],
}

pub(crate) struct Rows<'a, T, const W: usize> {
    head: Link<'a, T, W>,
    pages: usize,
}
impl<'a, T, const W: usize> Rows<'a, T, W> {
    pub const fn new() -> Self {
        assert!(W > 0);
        Self {
            head: Vec::new(),
            pages: 0,
        }
    }
    const PAGES: usize = size_of::<Block<'a, T, W>>().div_ceil(4096);
    pub fn pages(&self) -> usize {
        self.pages * Self::PAGES
    }
    pub fn len(&self) -> usize {
        self.pages * W
    }
    pub fn iter(&self) -> impl Iterator<Item = &Option<T>> {
        core::iter::successors(self.head.first(), |b| b.next.first()).flat_map(|b| b.slots.iter())
    }
    pub fn stable(&self, i: usize) -> usize {
        core::iter::successors(self.head.first(), |b| b.next.first())
            .nth(i / W)
            .expect("reserved row")
            .base
            + i % W
    }
    pub fn position(&self, slot: usize) -> Option<usize> {
        core::iter::successors(self.head.first(), |b| b.next.first())
            .position(|b| b.base == slot / W * W)
            .map(|i| i * W + slot % W)
    }
    pub fn vacant(&mut self, budget: &'a Budget<'a>, limit: usize) -> Result<usize, Error> {
        let mut base = 0;
        let mut live = 0;
        let mut index = 0;
        let mut free = None;
        let mut link = &mut self.head;
        while !link.is_empty() {
            let page = &mut link[0];
            base = page.base.checked_add(W).ok_or(Error::Quota)?;
            let matches = page.charge.billed_to(budget);
            for slot in &page.slots {
                if slot.is_some() {
                    live += 1;
                } else if matches && free.is_none() {
                    free = Some(index);
                }
                index += 1;
            }
            link = &mut page.next;
        }
        if live >= limit {
            return Err(Error::Quota);
        }
        if let Some(index) = free {
            return Ok(index);
        }
        base.checked_add(W).ok_or(Error::Quota)?;
        let (storage, charge) = super::reserve(budget, 1, Cost::default())?;
        *link = storage;
        link.push(Block {
            base,
            next: Vec::new(),
            charge,
            slots: core::array::from_fn(|_| None),
        });
        self.pages += 1;
        Ok(index)
    }
    /// Keep empty slots while a fallible removal could still need rollback.
    pub fn trim(&mut self) {
        let mut link = &mut self.head;
        while !link.is_empty() {
            if link[0].slots.iter().all(Option::is_none) {
                let next = core::mem::take(&mut link[0].next);
                *link = next;
                self.pages -= 1;
            } else {
                link = &mut link[0].next;
            }
        }
    }
}
impl<T, const W: usize> Index<usize> for Rows<'_, T, W> {
    type Output = Option<T>;
    fn index(&self, index: usize) -> &Self::Output {
        let mut block = &self.head[0];
        for _ in 0..index / W {
            block = &block.next[0];
        }
        &block.slots[index % W]
    }
}
impl<T, const W: usize> IndexMut<usize> for Rows<'_, T, W> {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        let mut block = &mut self.head[0];
        for _ in 0..index / W {
            block = &mut block.next[0];
        }
        &mut block.slots[index % W]
    }
}
impl<T, const W: usize> Drop for Rows<'_, T, W> {
    fn drop(&mut self) {
        // Iterative destruction also bounds stack use after partial setup.
        while let Some(mut block) = self.head.pop() {
            self.head = core::mem::take(&mut block.next);
        }
    }
}
