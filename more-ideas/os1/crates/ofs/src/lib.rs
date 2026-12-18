//! OrionFS: a small copy-on-write file system.
//!
//! * Live blocks are never overwritten. A commit writes new blocks, flushes,
//!   then atomically switches to them by writing one of two superblocks.
//!   A crash at any moment leaves the previous commit intact.
//! * Every pointer carries the checksum of the block it points to, so damage
//!   is detected at the first read, not discovered years later.
//! * There is no free-space structure on disk that could go stale: the bitmap
//!   is rebuilt at mount by walking the tree, which doubles as a full
//!   metadata check.
//!
//! Layout: blocks 0 and 1 are superblocks. Everything else hangs off the
//! inode table, which is itself stored like a file. Files are radix trees
//! with 256 pointers per node.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[cfg(test)]
mod tests;

pub const BLOCK: usize = 4096;
pub type Block = [u8; BLOCK];
const MAGIC: &[u8; 8] = b"ORIONFS1";
const INODE: usize = 64;
const FANOUT: u64 = 256;
pub const ROOT: u64 = 1;
pub const MAX_NAME: usize = 200;
/// Commit automatically once this many blocks are waiting in memory.
const MAX_DIRTY: usize = 4096;
const MAX_CACHE: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Io,
    /// A checksum did not match or a structure makes no sense.
    Corrupt,
    NotFormatted,
    NotFound,
    Exists,
    NotDir,
    IsDir,
    NoSpace,
    BadName,
}
pub type Result<T> = core::result::Result<T, Error>;

pub trait Disk {
    fn blocks(&self) -> u64;
    /// Read or write consecutive blocks.
    fn read(&mut self, block: u64, buf: &mut [u8]) -> Result<()>;
    fn write(&mut self, block: u64, buf: &[u8]) -> Result<()>;
    /// Make all completed writes durable before any later one.
    fn flush(&mut self) -> Result<()>;
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Ptr {
    block: u64, // 0 = hole
    sum: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    File,
    Dir,
}

/// A file's root: also used for the inode table itself.
#[derive(Clone, Copy, Debug, Default)]
struct Inode {
    kind: u8, // 0 free, 1 file, 2 directory
    height: u8,
    size: u64,
    mtime: u64,
    root: Ptr,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stat {
    pub kind: Kind,
    pub size: u64,
    pub mtime: u64,
}

fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn put(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

impl Inode {
    fn load(b: &[u8]) -> Inode {
        Inode {
            kind: b[0],
            height: b[1],
            size: u64_at(b, 8),
            mtime: u64_at(b, 16),
            root: Ptr { block: u64_at(b, 24), sum: u64_at(b, 32) },
        }
    }
    fn store(&self, b: &mut [u8]) {
        b[..INODE].fill(0);
        (b[0], b[1]) = (self.kind, self.height);
        for (o, v) in [(8, self.size), (16, self.mtime), (24, self.root.block), (32, self.root.sum)] {
            put(b, o, v);
        }
    }
    fn stat(&self) -> Stat {
        Stat { kind: if self.kind == 2 { Kind::Dir } else { Kind::File }, size: self.size, mtime: self.mtime }
    }
}

/// XXH64, the checksum behind every pointer.
pub fn checksum(data: &[u8]) -> u64 {
    const P: [u64; 5] = [
        0x9E37_79B1_85EB_CA87,
        0xC2B2_AE3D_27D4_EB4F,
        0x1656_67B1_9E37_79F9,
        0x85EB_CA77_C2B2_AE63,
        0x27D4_EB2F_1656_67C5,
    ];
    let round = |a: u64, v: u64| a.wrapping_add(v.wrapping_mul(P[1])).rotate_left(31).wrapping_mul(P[0]);
    let mut chunks = data.chunks_exact(32);
    let mut h = if data.len() >= 32 {
        let mut v = [P[0].wrapping_add(P[1]), P[1], 0, 0u64.wrapping_sub(P[0])];
        for c in &mut chunks {
            for (i, a) in v.iter_mut().enumerate() {
                *a = round(*a, u64_at(c, i * 8));
            }
        }
        let mut h = [1, 7, 12, 18].iter().zip(v).fold(0u64, |h, (r, a)| h.wrapping_add(a.rotate_left(*r)));
        for a in v {
            h = (h ^ round(0, a)).wrapping_mul(P[0]).wrapping_add(P[3]);
        }
        h
    } else {
        P[4]
    };
    h = h.wrapping_add(data.len() as u64);
    let mut words = chunks.remainder().chunks_exact(8);
    for w in &mut words {
        h = (h ^ round(0, u64_at(w, 0))).rotate_left(27).wrapping_mul(P[0]).wrapping_add(P[3]);
    }
    let mut rest = words.remainder();
    if rest.len() >= 4 {
        let w = u32::from_le_bytes(rest[..4].try_into().unwrap()) as u64;
        h = (h ^ w.wrapping_mul(P[0])).rotate_left(23).wrapping_mul(P[1]).wrapping_add(P[2]);
        rest = &rest[4..];
    }
    for b in rest {
        h = (h ^ (*b as u64).wrapping_mul(P[4])).rotate_left(11).wrapping_mul(P[0]);
    }
    h = (h ^ h >> 33).wrapping_mul(P[1]);
    h = (h ^ h >> 29).wrapping_mul(P[2]);
    h ^ h >> 32
}

pub struct Fs<D> {
    dev: D,
    generation: u64,
    total: u64,
    label: [u8; 32],
    itable: Inode,
    used: Vec<u64>,
    free: u64,
    hint: u64,
    /// New blocks of the running transaction, not yet on disk.
    dirty: BTreeMap<u64, Box<Block>>,
    /// Blocks of the last commit that the running transaction replaced. They
    /// stay reserved until the next commit is durable.
    retired: Vec<u64>,
    cache: BTreeMap<u64, Box<Block>>,
    free_inodes: Vec<u64>,
    changed: bool,
}

impl<D: Disk> Fs<D> {
    // ----- life cycle ---------------------------------------------------------

    pub fn format(mut dev: D, label: &str, now: u64) -> Result<Fs<D>> {
        let total = dev.blocks();
        if total < 16 {
            return Err(Error::NoSpace);
        }
        // Wipe both superblocks first so an old volume cannot come back.
        dev.write(0, &[0; 2 * BLOCK])?;
        dev.flush()?;
        let mut l = [0; 32];
        let n = label.len().min(32);
        l[..n].copy_from_slice(&label.as_bytes()[..n]);
        let mut fs = Fs::empty(dev, total, l);
        fs.set_inode(0, &Inode::default())?; // inode 0 is never used
        fs.set_inode(ROOT, &Inode { kind: 2, mtime: now, ..Default::default() })?;
        fs.free_inodes.clear();
        fs.changed = true;
        fs.commit()?;
        fs.commit_forced()?; // both superblocks valid from the start
        Ok(fs)
    }

    fn empty(dev: D, total: u64, label: [u8; 32]) -> Fs<D> {
        let mut used = vec![0u64; total.div_ceil(64) as usize];
        used[0] = 3;
        for b in total..used.len() as u64 * 64 {
            used[b as usize / 64] |= 1 << (b % 64);
        }
        Fs {
            dev,
            generation: 0,
            total,
            label,
            itable: Inode { kind: 1, ..Default::default() },
            used,
            free: total - 2,
            hint: 2,
            dirty: BTreeMap::new(),
            retired: Vec::new(),
            cache: BTreeMap::new(),
            free_inodes: Vec::new(),
            changed: false,
        }
    }

    pub fn mount(mut dev: D) -> Result<Fs<D>> {
        let mut raw = vec![0; 2 * BLOCK];
        dev.read(0, &mut raw)?;
        let mut best: Option<(u64, &[u8])> = None;
        for sb in raw.chunks_exact(BLOCK) {
            let ok = &sb[..8] == MAGIC && u64_at(sb, BLOCK - 8) == checksum(&sb[..BLOCK - 8]);
            if ok && best.is_none_or(|b| u64_at(sb, 8) > b.0) {
                best = Some((u64_at(sb, 8), sb));
            }
        }
        let (generation, sb) = best.ok_or(Error::NotFormatted)?;
        let total = u64_at(sb, 16);
        if total > dev.blocks() || total < 16 {
            return Err(Error::Corrupt);
        }
        let mut fs = Fs::empty(dev, total, sb[32..64].try_into().unwrap());
        fs.generation = generation;
        fs.itable = Inode::load(&sb[64..64 + INODE]);
        fs.mark(fs.itable)?;
        for ino in 1..fs.itable.size / INODE as u64 {
            let i = fs.inode(ino)?;
            if i.kind == 0 {
                fs.free_inodes.push(ino);
            } else {
                fs.mark(i)?;
            }
        }
        if fs.inode(ROOT)?.kind != 2 {
            return Err(Error::Corrupt);
        }
        Ok(fs)
    }

    /// Mark every block of a file as used, verifying metadata on the way.
    fn mark(&mut self, f: Inode) -> Result<()> {
        if f.height > 8 {
            return Err(Error::Corrupt);
        }
        let mut stack = vec![(f.root, f.height)];
        while let Some((p, h)) = stack.pop() {
            if p.block == 0 {
                continue;
            }
            let (w, bit) = (p.block as usize / 64, 1 << (p.block % 64));
            if p.block >= self.total || self.used[w] & bit != 0 {
                return Err(Error::Corrupt); // out of range or referenced twice
            }
            self.used[w] |= bit;
            self.free -= 1;
            if h > 0 {
                let n = self.load(p)?;
                stack.extend((0..FANOUT as usize).map(|i| (ptr_at(&n, i), h - 1)).filter(|c| c.0.block != 0));
            }
        }
        Ok(())
    }

    /// Make everything done so far durable and atomic.
    pub fn commit(&mut self) -> Result<()> {
        if self.changed { self.commit_forced() } else { Ok(()) }
    }

    fn commit_forced(&mut self) -> Result<()> {
        // Coalesce neighbouring blocks into single transfers.
        let mut run: Vec<u8> = Vec::new();
        let mut start = 0;
        for (&b, data) in &self.dirty {
            if !run.is_empty() && (b != start + (run.len() / BLOCK) as u64 || run.len() >= 1 << 20) {
                self.dev.write(start, &run)?;
                run.clear();
            }
            if run.is_empty() {
                start = b;
            }
            run.extend_from_slice(&data[..]);
        }
        if !run.is_empty() {
            self.dev.write(start, &run)?;
        }
        self.dev.flush()?;

        let mut sb = [0u8; BLOCK];
        sb[..8].copy_from_slice(MAGIC);
        put(&mut sb, 8, self.generation + 1);
        put(&mut sb, 16, self.total);
        sb[32..64].copy_from_slice(&self.label);
        self.itable.store(&mut sb[64..64 + INODE]);
        let sum = checksum(&sb[..BLOCK - 8]);
        put(&mut sb, BLOCK - 8, sum);
        self.dev.write((self.generation + 1) % 2, &sb)?;
        self.dev.flush()?;

        self.generation += 1;
        for b in core::mem::take(&mut self.retired) {
            self.release(b);
        }
        self.cache.append(&mut self.dirty);
        self.trim_cache();
        self.changed = false;
        Ok(())
    }

    pub fn label(&self) -> &str {
        let n = self.label.iter().position(|c| *c == 0).unwrap_or(32);
        core::str::from_utf8(&self.label[..n]).unwrap_or("")
    }
    pub fn total_blocks(&self) -> u64 {
        self.total
    }
    pub fn free_blocks(&self) -> u64 {
        self.free
    }
    pub fn is_dirty(&self) -> bool {
        self.changed
    }
    pub fn into_disk(self) -> D {
        self.dev
    }

    // ----- blocks ----------------------------------------------------------------

    fn release(&mut self, b: u64) {
        self.used[b as usize / 64] &= !(1 << (b % 64));
        self.free += 1;
        self.cache.remove(&b);
    }
    fn alloc(&mut self) -> Result<u64> {
        let n = self.used.len();
        for i in 0..=n {
            let w = (self.hint as usize / 64 + i) % n;
            if self.used[w] != !0 {
                let b = w as u64 * 64 + (!self.used[w]).trailing_zeros() as u64;
                self.used[w] |= 1 << (b % 64);
                self.free -= 1;
                self.hint = b;
                return Ok(b);
            }
        }
        Err(Error::NoSpace)
    }
    /// Give up a block: at once if it was created in this transaction,
    /// otherwise after the next commit.
    fn discard(&mut self, p: Ptr) {
        if p.block == 0 {
        } else if self.dirty.remove(&p.block).is_some() {
            self.release(p.block);
        } else {
            self.retired.push(p.block);
        }
    }
    fn trim_cache(&mut self) {
        if self.cache.len() > MAX_CACHE {
            self.cache.clear();
        }
    }
    fn load(&mut self, p: Ptr) -> Result<Box<Block>> {
        if p.block == 0 {
            return Ok(Box::new([0; BLOCK]));
        }
        if let Some(b) = self.dirty.get(&p.block).or_else(|| self.cache.get(&p.block)) {
            return Ok(b.clone());
        }
        if p.block >= self.total {
            return Err(Error::Corrupt);
        }
        let mut b = Box::new([0; BLOCK]);
        self.dev.read(p.block, &mut b[..])?;
        if checksum(&b[..]) != p.sum {
            return Err(Error::Corrupt);
        }
        self.trim_cache();
        self.cache.insert(p.block, b.clone());
        Ok(b)
    }
    /// Store a new version of the block at `old`, copying on write.
    fn store(&mut self, old: Ptr, data: Box<Block>) -> Result<Ptr> {
        let sum = checksum(&data[..]);
        let block = if self.dirty.contains_key(&old.block) {
            old.block
        } else {
            let b = self.alloc()?;
            self.discard(old);
            b
        };
        self.dirty.insert(block, data);
        self.changed = true;
        Ok(Ptr { block, sum })
    }

    // ----- radix trees --------------------------------------------------------------

    fn find(&mut self, f: &Inode, idx: u64) -> Result<Ptr> {
        if f.height < 8 && idx >> (8 * f.height) != 0 {
            return Ok(Ptr::default());
        }
        let (mut p, mut h) = (f.root, f.height);
        while h > 0 && p.block != 0 {
            h -= 1;
            let node = self.load(p)?;
            p = ptr_at(&node, (idx >> (8 * h) & 255) as usize);
        }
        Ok(p)
    }
    fn set(&mut self, p: Ptr, height: u8, idx: u64, data: Box<Block>) -> Result<Ptr> {
        if height == 0 {
            return self.store(p, data);
        }
        let mut node = self.load(p)?;
        let i = (idx >> (8 * (height - 1)) & 255) as usize;
        let child = self.set(ptr_at(&node, i), height - 1, idx, data)?;
        put(&mut node[..], i * 16, child.block);
        put(&mut node[..], i * 16 + 8, child.sum);
        self.store(p, node)
    }
    fn set_block(&mut self, f: &mut Inode, idx: u64, data: Box<Block>) -> Result<()> {
        while f.height < 8 && idx >> (8 * f.height) != 0 {
            if f.root.block != 0 {
                let mut node = Box::new([0; BLOCK]);
                put(&mut node[..], 0, f.root.block);
                put(&mut node[..], 8, f.root.sum);
                f.root = self.store(Ptr::default(), node)?;
            }
            f.height += 1;
        }
        f.root = self.set(f.root, f.height, idx, data)?;
        Ok(())
    }
    fn free_tree(&mut self, f: &mut Inode) -> Result<()> {
        let mut stack = vec![(f.root, f.height)];
        while let Some((p, h)) = stack.pop() {
            if p.block != 0 {
                if h > 0 {
                    let n = self.load(p)?;
                    stack.extend((0..FANOUT as usize).map(|i| (ptr_at(&n, i), h - 1)));
                }
                self.discard(p);
            }
        }
        (f.root, f.height, f.size) = (Ptr::default(), 0, 0);
        self.changed = true;
        Ok(())
    }

    fn read_in(&mut self, f: &Inode, off: u64, buf: &mut [u8]) -> Result<usize> {
        let n = (f.size.saturating_sub(off)).min(buf.len() as u64) as usize;
        let mut done = 0;
        while done < n {
            let at = off + done as u64;
            let (o, l) = ((at % BLOCK as u64) as usize, n - done);
            let l = l.min(BLOCK - o);
            let p = self.find(f, at / BLOCK as u64)?;
            buf[done..done + l].copy_from_slice(&self.load(p)?[o..o + l]);
            done += l;
        }
        Ok(n)
    }
    fn write_in(&mut self, f: &mut Inode, off: u64, data: &[u8]) -> Result<()> {
        let mut done = 0;
        while done < data.len() {
            let at = off + done as u64;
            let (o, idx) = ((at % BLOCK as u64) as usize, at / BLOCK as u64);
            let l = (data.len() - done).min(BLOCK - o);
            let mut b = if l == BLOCK {
                Box::new([0; BLOCK])
            } else {
                let p = self.find(f, idx)?;
                self.load(p)?
            };
            b[o..o + l].copy_from_slice(&data[done..done + l]);
            self.set_block(f, idx, b)?;
            done += l;
        }
        f.size = f.size.max(off + data.len() as u64);
        Ok(())
    }

    /// Refuse an operation up front if it might run out of space half way.
    fn reserve(&self, bytes: usize) -> Result<()> {
        let need = (bytes / BLOCK) as u64 + (bytes / BLOCK / 256) as u64 + 24;
        if self.free > need { Ok(()) } else { Err(Error::NoSpace) }
    }

    // ----- inodes -------------------------------------------------------------------------

    fn inode(&mut self, ino: u64) -> Result<Inode> {
        let mut b = [0; INODE];
        let t = self.itable;
        if self.read_in(&t, ino * INODE as u64, &mut b)? != INODE {
            return Err(Error::Corrupt);
        }
        Ok(Inode::load(&b))
    }
    fn set_inode(&mut self, ino: u64, i: &Inode) -> Result<()> {
        let mut b = [0; INODE];
        i.store(&mut b);
        let mut t = self.itable;
        let r = self.write_in(&mut t, ino * INODE as u64, &b);
        self.itable = t;
        r
    }
    fn new_inode(&mut self, kind: u8, now: u64) -> Result<u64> {
        let ino = self.free_inodes.pop().unwrap_or(self.itable.size / INODE as u64);
        self.set_inode(ino, &Inode { kind, mtime: now, ..Default::default() })?;
        Ok(ino)
    }

    // ----- directories ----------------------------------------------------------------------

    fn entries(&mut self, dir: u64) -> Result<Vec<(String, u64)>> {
        let i = self.inode(dir)?;
        if i.kind != 2 {
            return Err(Error::NotDir);
        }
        let mut raw = vec![0; i.size as usize];
        self.read_in(&i, 0, &mut raw)?;
        let (mut v, mut at) = (Vec::new(), 0);
        while at + 9 <= raw.len() {
            let (ino, l) = (u64_at(&raw, at), raw[at + 8] as usize);
            let name = raw.get(at + 9..at + 9 + l).ok_or(Error::Corrupt)?;
            v.push((String::from_utf8(name.to_vec()).map_err(|_| Error::Corrupt)?, ino));
            at += 9 + l;
        }
        Ok(v)
    }
    fn set_entries(&mut self, dir: u64, list: &[(String, u64)], now: u64) -> Result<()> {
        let mut raw = Vec::new();
        for (n, ino) in list {
            raw.extend_from_slice(&ino.to_le_bytes());
            raw.push(n.len() as u8);
            raw.extend_from_slice(n.as_bytes());
        }
        let mut i = self.inode(dir)?;
        self.free_tree(&mut i)?;
        self.write_in(&mut i, 0, &raw)?;
        i.mtime = now;
        self.set_inode(dir, &i)
    }

    fn lookup(&mut self, path: &str) -> Result<u64> {
        let mut at = ROOT;
        for part in parts(path)? {
            at = self.entries(at)?.into_iter().find(|e| e.0 == part).ok_or(Error::NotFound)?.1;
        }
        Ok(at)
    }
    /// The directory that contains `path`, and the last component.
    fn parent<'p>(&mut self, path: &'p str) -> Result<(u64, &'p str)> {
        let p = parts(path)?;
        let (name, dirs) = p.split_last().ok_or(Error::BadName)?;
        let mut at = ROOT;
        for d in dirs {
            at = self.entries(at)?.into_iter().find(|e| e.0 == *d).ok_or(Error::NotFound)?.1;
        }
        Ok((at, name))
    }

    // ----- public operations --------------------------------------------------------------------

    pub fn stat(&mut self, path: &str) -> Result<Stat> {
        let ino = self.lookup(path)?;
        Ok(self.inode(ino)?.stat())
    }
    pub fn list(&mut self, path: &str) -> Result<Vec<(String, Stat)>> {
        let dir = self.lookup(path)?;
        let mut v = Vec::new();
        for (n, ino) in self.entries(dir)? {
            v.push((n, self.inode(ino)?.stat()));
        }
        Ok(v)
    }
    pub fn read(&mut self, path: &str, off: u64, buf: &mut [u8]) -> Result<usize> {
        let ino = self.lookup(path)?;
        let i = self.inode(ino)?;
        if i.kind != 1 {
            return Err(Error::IsDir);
        }
        self.read_in(&i, off, buf)
    }
    /// Write at an offset, creating the file if needed. `truncate` empties it
    /// first.
    pub fn write(&mut self, path: &str, off: u64, data: &[u8], truncate: bool, now: u64) -> Result<()> {
        self.reserve(data.len())?;
        let (dir, name) = self.parent(path)?;
        let mut list = self.entries(dir)?;
        let ino = match list.iter().find(|e| e.0 == name) {
            Some(e) => e.1,
            None => {
                let ino = self.new_inode(1, now)?;
                list.push((name.into(), ino));
                self.set_entries(dir, &list, now)?;
                ino
            }
        };
        let mut i = self.inode(ino)?;
        if i.kind != 1 {
            return Err(Error::IsDir);
        }
        if truncate {
            self.free_tree(&mut i)?;
        }
        self.write_in(&mut i, off, data)?;
        i.mtime = now;
        self.set_inode(ino, &i)?;
        self.relieve()
    }
    pub fn mkdir(&mut self, path: &str, now: u64) -> Result<()> {
        self.reserve(0)?;
        let (dir, name) = self.parent(path)?;
        let mut list = self.entries(dir)?;
        if list.iter().any(|e| e.0 == name) {
            return Err(Error::Exists);
        }
        let ino = self.new_inode(2, now)?;
        list.push((name.into(), ino));
        self.set_entries(dir, &list, now)?;
        self.relieve()
    }
    /// Remove a file, or a directory with everything below it.
    pub fn remove(&mut self, path: &str, now: u64) -> Result<()> {
        let (dir, name) = self.parent(path)?;
        let mut list = self.entries(dir)?;
        let at = list.iter().position(|e| e.0 == name).ok_or(Error::NotFound)?;
        let (_, ino) = list.remove(at);
        self.set_entries(dir, &list, now)?;
        self.remove_inode(ino)?;
        self.relieve()
    }
    fn remove_inode(&mut self, ino: u64) -> Result<()> {
        let mut stack = vec![ino];
        while let Some(ino) = stack.pop() {
            let mut i = self.inode(ino)?;
            if i.kind == 2 {
                stack.extend(self.entries(ino)?.into_iter().map(|e| e.1));
            }
            self.free_tree(&mut i)?;
            self.set_inode(ino, &Inode::default())?;
            self.free_inodes.push(ino);
        }
        Ok(())
    }
    /// Move, atomically replacing a file that already has the new name. Saving
    /// to a temporary name and renaming never loses the old version.
    pub fn rename(&mut self, from: &str, to: &str, now: u64) -> Result<()> {
        self.reserve(0)?;
        let (f, t) = (parts(from)?, parts(to)?);
        if f == t {
            return self.lookup(from).map(drop);
        }
        if t.len() >= f.len() && t[..f.len()] == f[..] {
            return Err(Error::BadName); // into itself
        }
        let (fd, fname) = self.parent(from)?;
        let (td, tname) = self.parent(to)?;
        let mut src = self.entries(fd)?;
        let at = src.iter().position(|e| e.0 == fname).ok_or(Error::NotFound)?;
        let (_, ino) = src.remove(at);
        let mut dst = if fd == td { src.clone() } else { self.entries(td)? };
        let old = dst.iter().position(|e| e.0 == tname).map(|i| dst.remove(i).1);
        if let Some(o) = old
            && (self.inode(o)?.kind == 2 || self.inode(ino)?.kind == 2)
        {
            return Err(Error::Exists);
        }
        dst.push((tname.into(), ino));
        if fd != td {
            self.set_entries(fd, &src, now)?;
        }
        self.set_entries(td, &dst, now)?;
        if let Some(o) = old {
            self.remove_inode(o)?;
        }
        self.relieve()
    }

    /// Bound memory use between explicit commits.
    fn relieve(&mut self) -> Result<()> {
        let tight = self.retired.len() as u64 > self.free;
        if self.dirty.len() > MAX_DIRTY || tight { self.commit() } else { Ok(()) }
    }
}

fn ptr_at(b: &Block, i: usize) -> Ptr {
    Ptr { block: u64_at(b, i * 16), sum: u64_at(b, i * 16 + 8) }
}

/// Split and validate a path. Empty components are ignored; `.` and `..` do
/// not exist, so a path can never climb out of its root.
fn parts(path: &str) -> Result<Vec<&str>> {
    let v: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let bad = |p: &&str| *p == "." || *p == ".." || p.len() > MAX_NAME || p.chars().any(|c| c.is_control());
    if v.iter().any(bad) { Err(Error::BadName) } else { Ok(v) }
}
