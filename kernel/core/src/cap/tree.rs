//! Index links stay private to the kernel. A recycled index cannot match a
//! retained snapshot without the original, never reused ticket.
use super::{HandlePage, Resolved, WIDTH};
use core::sync::atomic::{AtomicU64, Ordering};
use quartz_abi::Error;

static NEXT: AtomicU64 = AtomicU64::new(1);
fn ticket(next: &AtomicU64) -> Result<u64, Error> {
    next.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| Error::Quota)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    index: u32,
    ticket: u64,
}
impl Key {
    pub(super) const NONE: Self = Self {
        index: u32::MAX,
        ticket: 0,
    };
    pub(super) fn new(page: usize, index: usize) -> Result<Self, Error> {
        let index = page
            .checked_mul(WIDTH)
            .and_then(|n| n.checked_add(index))
            .and_then(|i| u32::try_from(i).ok())
            .filter(|&i| i != u32::MAX)
            .ok_or(Error::Quota)?;
        Ok(Self {
            index,
            ticket: ticket(&NEXT)?,
        })
    }
}

const NIL: u32 = u32::MAX;
#[derive(Clone, Copy)]
pub(super) struct Node {
    ticket: u64,
    parent: u32,
    first: u32,
    next: u32,
    prev: u32,
    slot: Option<u16>,
    marked: bool,
    issued: bool,
}
impl Node {
    pub(super) const EMPTY: Self = Self {
        ticket: 0,
        parent: NIL,
        first: NIL,
        next: NIL,
        prev: NIL,
        slot: None,
        marked: false,
        issued: false,
    };
    pub(super) fn free(&self) -> bool {
        self.ticket == 0
    }
}
fn get(pages: &[HandlePage<'_>], i: u32) -> Node {
    pages[i as usize / WIDTH].rows[i as usize % WIDTH].node
}
fn node<'a>(pages: &'a mut [HandlePage<'_>], i: u32) -> &'a mut Node {
    &mut pages[i as usize / WIDTH].rows[i as usize % WIDTH].node
}

#[derive(Clone, Copy)]
pub struct Branch<'a> {
    root: Key,
    pages: &'a [HandlePage<'a>],
    count: usize,
}
impl Branch<'_> {
    pub fn descendants(self) -> usize {
        self.count
    }
    /// A snapshot survives close of its own handle. Its immediate issuer
    /// stays indexed while an ancestor can still revoke that snapshot.
    pub fn contains(self, cap: &Resolved) -> bool {
        let key = cap.issuer;
        if key == self.root {
            return true;
        }
        let i = key.index as usize;
        self.pages
            .get(i / WIDTH)
            .and_then(|p| p.rows.get(i % WIDTH).map(|row| &row.node))
            .is_some_and(|n| n.marked && n.ticket == key.ticket)
    }
}

pub(super) fn link(pages: &mut [HandlePage<'_>], key: Key, issuer: Key, slot: usize) {
    let parent = issuer.index;
    let mut n = Node {
        ticket: key.ticket,
        parent,
        slot: Some(slot as u16),
        ..Node::EMPTY
    };
    if parent != NIL {
        let p = node(pages, parent);
        p.issued = true;
        n.next = core::mem::replace(&mut p.first, key.index);
        if n.next != NIL {
            node(pages, n.next).prev = key.index;
        }
    }
    *node(pages, key.index) = n;
    pages[key.index as usize / WIDTH].used += 1;
}

fn detach(pages: &mut [HandlePage<'_>], i: u32) {
    let n = get(pages, i);
    if n.prev != NIL {
        node(pages, n.prev).next = n.next;
    } else if n.parent != NIL {
        node(pages, n.parent).first = n.next;
    }
    if n.next != NIL {
        node(pages, n.next).prev = n.prev;
    }
    let n = node(pages, i);
    n.parent = NIL;
    n.prev = NIL;
    n.next = NIL;
}

fn free(pages: &mut [HandlePage<'_>], i: u32) {
    detach(pages, i);
    *node(pages, i) = Node::EMPTY;
    let page = &mut pages[i as usize / WIDTH];
    page.used -= 1;
    if page.used == 0 {
        page.rows = alloc::vec::Vec::new();

        page.page = None;
    }
}

pub(super) fn close(pages: &mut [HandlePage<'_>], key: Key) {
    let n = node(pages, key.index);
    n.slot = None;
    if n.parent != NIL {
        // A closed issuer anchors even a closed child's outstanding mappings.
        if !n.issued {
            free(pages, key.index);
        }
        return;
    }
    // No authority above this root remains. Promote live descendants and
    // discard closed anchors without recursing on attacker-controlled depth.
    let mut i = key.index;
    loop {
        let n = get(pages, i);
        if n.slot.is_some() {
            detach(pages, i);
        } else if n.first != NIL {
            i = n.first;
            continue;
        } else {
            free(pages, i);
        }
        if n.parent == NIL {
            break;
        }
        i = n.parent;
    }
}

pub(super) fn mark<'a>(pages: &'a mut [HandlePage<'_>], root: Key) -> Branch<'a> {
    let mut count = 0;
    let mut i = get(pages, root.index).first;
    while i != NIL {
        let n = get(pages, i);
        node(pages, i).marked = true;
        count += 1;
        if n.first != NIL {
            i = n.first;
            continue;
        }
        while i != root.index && get(pages, i).next == NIL {
            i = get(pages, i).parent;
        }
        i = if i == root.index {
            NIL
        } else {
            get(pages, i).next
        };
    }
    Branch { root, pages, count }
}

pub(super) fn drain<'a>(
    pages: &mut [HandlePage<'a>],
    root: Key,
    mut release: impl FnMut(&mut HandlePage<'a>, usize),
) -> usize {
    let mut i = root.index;
    let mut count = 0;
    loop {
        let n = get(pages, i);
        if n.first != NIL {
            i = n.first;
            continue;
        }
        if i == root.index {
            break;
        }
        if let Some(slot) = n.slot {
            release(&mut pages[i as usize / WIDTH], usize::from(slot));
            count += 1;
        }
        free(pages, i);
        i = n.parent;
    }
    node(pages, root.index).issued = false;
    count
}

#[test]
fn user_e3_exhausted_lineage_never_wraps() {
    let next = AtomicU64::new(u64::MAX - 1);
    assert_eq!(ticket(&next), Ok(u64::MAX - 1));
    for _ in 0..2 {
        assert_eq!(ticket(&next), Err(Error::Quota));
    }
}
