//! Packed, payer-private rows with stable keys. The page directory and
//! secondary indexes are AVL trees. Rotations move links, never payloads.
//! Index mutation and removal do not allocate.
use super::{Budget, Charge, Cost};
use alloc::vec::Vec;
use quartz_abi::Error;

type Pages<'a, T, const W: usize, const N: usize> = Vec<Block<'a, T, W, N>>;
struct Block<'a, T, const W: usize, const N: usize> {
    side: [Pages<'a, T, W, N>; 2],
    id: u32,
    height: u8,
    used: usize,
    size: u32,
    free: Link,
    debit: Charge<'a>,
    rows: [Option<Row<T, N>>; W],
}
impl<'a, T, const W: usize, const N: usize> Block<'a, T, W, N> {
    fn h(v: &[Self]) -> u8 {
        v.first().map_or(0, |p| p.height)
    }
    fn update(&mut self) {
        self.size = 1 + self
            .side
            .iter()
            .map(|v| v.first().map_or(0, |p| p.size))
            .sum::<u32>();
        self.height = 1 + Self::h(&self.side[0]).max(Self::h(&self.side[1]));
    }
    fn rotate(v: &mut Vec<Self>, d: usize) {
        let mut top = core::mem::take(&mut v[0].side[d]);
        v[0].side[d] = core::mem::take(&mut top[0].side[1 - d]);
        v[0].update();
        top[0].side[1 - d] = core::mem::take(v);
        top[0].update();
        *v = top;
    }
    fn balance(v: &mut Vec<Self>) {
        v[0].update();
        for d in 0..2 {
            if Self::h(&v[0].side[d]) > Self::h(&v[0].side[1 - d]) + 1 {
                let child = &mut v[0].side[d];
                if Self::h(&child[0].side[1 - d]) > Self::h(&child[0].side[d]) {
                    Self::rotate(child, 1 - d);
                }
                Self::rotate(v, d);
                return;
            }
        }
    }
    fn append(v: &mut Vec<Self>, page: Vec<Self>) {
        if v.is_empty() {
            *v = page;
            return;
        }
        let d = usize::from(page[0].id > v[0].id);
        Self::append(&mut v[0].side[d], page);
        Self::balance(v);
    }
    fn first(v: &mut Vec<Self>) -> Vec<Self> {
        if v[0].side[0].is_empty() {
            let right = core::mem::take(&mut v[0].side[1]);
            return core::mem::replace(v, right);
        }
        let p = Self::first(&mut v[0].side[0]);
        Self::balance(v);
        p
    }
    fn remove(v: &mut Vec<Self>, id: u32) {
        if v[0].id != id - id % W as u32 {
            let d = usize::from(id > v[0].id);
            Self::remove(&mut v[0].side[d], id);
        } else {
            v[0].used -= 1;
            if v[0].used == 0 {
                let mut sides = core::mem::take(&mut v[0].side);
                if sides[1].is_empty() {
                    *v = core::mem::take(&mut sides[0]);
                    return;
                }
                *v = Self::first(&mut sides[1]);
                v[0].side = sides;
            }
        }
        Self::balance(v);
    }
}

const NIL: u32 = u32::MAX;
#[derive(Clone, Copy)]
struct Link {
    side: [u32; 2],
    height: u8,
    len: u32,
}
impl Link {
    const LEAF: Self = Self {
        side: [NIL; 2],
        height: 1,
        len: 1,
    };
}
struct Row<T, const N: usize> {
    item: T,
    links: [Link; N],
}
pub(crate) trait Keys {
    fn key(&self, tree: usize) -> (u64, u64);
}
pub(crate) struct Indexed<'a, T, const W: usize, const N: usize> {
    pages: Pages<'a, T, W, N>,
    root: [u32; N],
    // Index N is on the block headers, independently of row zero.
    available: u32,
    #[cfg(test)]
    directory: core::cell::Cell<u64>,

    #[cfg(test)]
    visits: core::cell::Cell<u64>,
}

impl<'a, T: Keys, const W: usize, const N: usize> Indexed<'a, T, W, N> {
    pub const fn new() -> Self {
        assert!(W > 0 && N > 0);
        Self {
            pages: Vec::new(),
            root: [NIL; N],
            available: NIL,
            #[cfg(test)]
            directory: core::cell::Cell::new(0),
            #[cfg(test)]
            visits: core::cell::Cell::new(0),
        }
    }
    #[cfg(test)]
    pub fn visits(&self) -> u64 {
        self.visits.get()
    }
    pub fn pages(&self) -> usize {
        self.pages.first().map_or(0, |p| p.size as usize)
            * size_of::<Block<'a, T, W, N>>().div_ceil(4096)
    }
    fn block(&self, i: u32) -> &Block<'a, T, W, N> {
        let mut page = &self.pages;
        let base = i - i % W as u32;
        loop {
            #[cfg(test)]
            self.directory.set(self.directory.get() + 1);
            let p = &page[0];
            if p.id == base {
                return p;
            }
            page = &p.side[usize::from(base > p.id)];
        }
    }
    fn block_mut(&mut self, i: u32) -> &mut Block<'a, T, W, N> {
        let mut page = &mut self.pages;
        let base = i - i % W as u32;
        loop {
            #[cfg(test)]
            self.directory.set(self.directory.get() + 1);
            let p = &mut page[0];
            if p.id == base {
                return p;
            }
            page = &mut p.side[usize::from(base > p.id)];
        }
    }
    #[cfg(test)]
    pub fn walks(&self) -> u64 {
        self.directory.get()
    }
    fn row(&self, i: u32) -> &Row<T, N> {
        self.block(i).rows[i as usize % W]
            .as_ref()
            .expect("live indexed row")
    }
    fn row_mut(&mut self, i: u32) -> &mut Row<T, N> {
        self.block_mut(i).rows[i as usize % W]
            .as_mut()
            .expect("live indexed row")
    }
    pub fn at(&self, i: u32) -> &T {
        &self.row(i).item
    }
    // Callers can update only fields outside the indexed keys.
    pub fn at_mut(&mut self, i: u32) -> &mut T {
        &mut self.row_mut(i).item
    }
    fn link(&self, t: usize, i: u32) -> Link {
        if i == NIL {
            Link {
                height: 0,
                len: 0,
                ..Link::LEAF
            }
        } else if t == N {
            self.block(i).free
        } else {
            self.row(i).links[t]
        }
    }
    pub fn len(&self) -> usize {
        self.link(0, self.root[0]).len as usize
    }
    fn update(&mut self, t: usize, i: u32, side: [u32; 2]) {
        let [l, r] = side.map(|j| self.link(t, j));
        let target = if t == N {
            &mut self.block_mut(i).free
        } else {
            &mut self.row_mut(i).links[t]
        };
        *target = Link {
            side,
            height: l.height.max(r.height) + 1,
            len: l.len + r.len + 1,
        };
    }
    fn rotate(&mut self, t: usize, i: u32, d: usize) -> u32 {
        let mut a = self.link(t, i).side;
        let j = a[d];
        let mut b = self.link(t, j).side;
        a[d] = b[1 - d];
        b[1 - d] = i;
        self.update(t, i, a);
        self.update(t, j, b);
        j
    }
    fn balance(&mut self, t: usize, i: u32, mut side: [u32; 2]) -> u32 {
        let links = side.map(|j| self.link(t, j));
        for d in 0..2 {
            if links[d].height > links[1 - d].height + 1 {
                let sub = links[d].side;
                if self.link(t, sub[1 - d]).height > self.link(t, sub[d]).height {
                    side[d] = self.rotate(t, side[d], 1 - d);
                }
                self.update(t, i, side);
                return self.rotate(t, i, d);
            }
        }
        self.update(t, i, side);
        i
    }
    fn key(&self, t: usize, i: u32) -> (u64, u64) {
        #[cfg(test)]
        self.visits.set(self.visits.get() + 1);
        if t == N {
            (self.block(i).debit.payer_key(), 0)
        } else {
            self.at(i).key(t)
        }
    }
    fn detach_first(&mut self, t: usize, i: u32) -> (u32, u32) {
        let mut side = self.link(t, i).side;
        if side[0] == NIL {
            return (i, side[1]);
        }
        let (first, next) = self.detach_first(t, side[0]);
        side[0] = next;
        (first, self.balance(t, i, side))
    }
    fn edit(&mut self, t: usize, i: u32, j: u32) -> u32 {
        if i == NIL {
            return j;
        }
        let mut side = self.link(t, i).side;
        if i == j {
            if side[1] == NIL {
                return side[0];
            }
            let (top, right) = self.detach_first(t, side[1]);
            return self.balance(t, top, [side[0], right]);
        }
        let d = usize::from((self.key(t, j), j) > (self.key(t, i), i));
        side[d] = self.edit(t, side[d], j);
        self.balance(t, i, side)
    }
    pub fn find(&self, t: usize, key: (u64, u64)) -> Option<u32> {
        let mut i = if t == N { self.available } else { self.root[t] };
        while i != NIL {
            let k = self.key(t, i);
            if k == key {
                return Some(i);
            }
            i = self.link(t, i).side[usize::from(key > k)];
        }
        None
    }
    /// Greatest key no larger than the query, for interval lookup by base.
    pub(crate) fn floor(&self, t: usize, key: (u64, u64)) -> Option<u32> {
        let mut i = self.root[t];
        let mut best = None;
        while i != NIL {
            let right = self.key(t, i) <= key;
            if right {
                best = Some(i);
            }
            i = self.link(t, i).side[usize::from(right)];
        }
        best
    }
    pub fn lower(&self, t: usize, key: (u64, u64)) -> Option<u32> {
        let mut i = self.root[t];
        let mut best = None;
        while i != NIL {
            let left = key <= self.key(t, i);
            if left {
                best = Some(i);
            }
            i = self.link(t, i).side[usize::from(!left)];
        }
        best
    }
    pub fn count(&self, t: usize, key: (u64, u64)) -> usize {
        let rank = |inclusive: bool| {
            let mut i = self.root[t];
            let mut n = 0;
            while i != NIL {
                let k = self.key(t, i);
                let right = k < key || inclusive && k == key;
                let side = self.link(t, i).side;
                if right {
                    n += 1 + self.link(t, side[0]).len as usize;
                }
                i = side[usize::from(right)];
            }
            n
        };
        rank(true) - rank(false)
    }
    fn gap(&self) -> Result<u32, Error> {
        let mut pages = &self.pages;
        let mut lo = 0;
        while let Some(p) = pages.first() {
            let left = p.side[0].first().map_or(0, |p| p.size);
            if p.id / W as u32 == lo + left {
                lo += 1 + left;
                pages = &p.side[1]
            } else {
                pages = &p.side[0]
            }
        }
        lo.checked_mul(W as u32)
            .filter(|id| *id <= NIL - W as u32)
            .ok_or(Error::Quota)
    }
    pub fn insert(&mut self, b: &'a Budget<'a>, limit: usize, item: T) -> Result<u32, Error> {
        if self.len() >= limit {
            return Err(Error::Quota);
        }
        let mut row = Some(Row {
            item,
            links: [Link::LEAF; N],
        });
        let id = if let Some(base) = self.find(N, (core::ptr::from_ref(b).addr() as u64, 0)) {
            let page = self.block_mut(base);
            let offset = page
                .rows
                .iter()
                .position(Option::is_none)
                .ok_or(Error::Busy)?;
            page.rows[offset] = row.take();
            page.used += 1;
            if page.used == W {
                self.available = self.edit(N, self.available, base);
            }
            base + offset as u32
        } else {
            let id = self.gap()?;
            let (mut v, debit) = super::reserve(b, 1, Cost::default())?;
            v.push(Block {
                side: Default::default(),
                id,
                used: 1,
                height: 1,
                size: 1,
                free: Link::LEAF,
                debit,
                rows: core::array::from_fn(|_| row.take()),
            });
            Block::append(&mut self.pages, v);
            if W > 1 {
                self.available = self.edit(N, self.available, id);
            }
            id
        };
        for t in 0..N {
            self.root[t] = self.edit(t, self.root[t], id);
        }
        Ok(id)
    }
    pub fn change(&mut self, i: u32, t: usize, modify: impl FnOnce(&mut T)) {
        self.root[t] = self.edit(t, self.root[t], i);
        modify(self.at_mut(i));
        self.row_mut(i).links[t] = Link::LEAF;
        self.root[t] = self.edit(t, self.root[t], i);
    }
    pub fn unlink(&mut self, i: u32) {
        for t in 0..N {
            self.root[t] = self.edit(t, self.root[t], i);
        }
    }
    pub fn remove(&mut self, i: u32) -> T {
        self.unlink(i);
        self.release(i)
    }
    // A detached row may remain on the caller's cleanup list until
    // outstanding borrows of the capability tree have ended.
    pub fn release(&mut self, i: u32) -> T {
        let base = i - i % W as u32;
        if W > 1 {
            let used = self.block(i).used;
            if used == W {
                self.block_mut(i).free = Link::LEAF;
            }
            if used == W || used == 1 {
                self.available = self.edit(N, self.available, base);
            }
        }
        let mut v = &mut self.pages;
        while v[0].id != base {
            let d = usize::from(base > v[0].id);
            v = &mut v[0].side[d];
        }
        let row = v[0].rows[i as usize % W].take().expect("live indexed row");
        Block::remove(&mut self.pages, i);
        row.item
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Sample(u64);
    impl Keys for Sample {
        fn key(&self, _: usize) -> (u64, u64) {
            (self.0, 0)
        }
    }
    #[test]
    fn user_g6_sparse_payer_pages_and_holes() {
        let banks: [_; 256] = core::array::from_fn(|_| {
            Budget::new(
                Cost {
                    tables: 1,
                    ..Cost::default()
                },
                Cost::default(),
            )
            .unwrap()
        });
        let mut ix = Indexed::<Sample, 12, 1>::new();
        for (i, b) in banks.iter().enumerate() {
            ix.insert(b, 1024, Sample(i as u64)).unwrap();
        }
        for cycle in 0..12 {
            for i in 0..256 {
                let j = i * 113 % 256;
                let before = ix.visits();
                let p = ix.insert(&banks[j], 1024, Sample(500 + cycle)).unwrap();
                assert!(ix.visits() - before < 96);
                assert_eq!(ix.remove(p).0, 500 + cycle);
            }
        }
        for i in 0..256 {
            let j = i * 37 % 256;
            let k = ix.find(0, (j, 0)).unwrap();
            assert_eq!(ix.remove(k).0, j);
            assert_eq!(banks[j as usize].used(), Cost::default());
        }
        assert_eq!(ix.pages(), 0);
    }
}
