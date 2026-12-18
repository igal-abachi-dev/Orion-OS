//! x86-64 four-level page tables, independent of how table memory is reached.

pub const P: u64 = 1;
pub const W: u64 = 1 << 1;
pub const U: u64 = 1 << 2;
/// With the PAT the kernel programs, "write-through" selects write-combining.
pub const PWT: u64 = 1 << 3;
pub const PCD: u64 = 1 << 4;
pub const PS: u64 = 1 << 7;
pub const G: u64 = 1 << 8;
pub const NX: u64 = 1 << 63;
pub const ADDR: u64 = 0x000F_FFFF_FFFF_F000;
const M2: u64 = 2 << 20;
const G1: u64 = 1 << 30;

pub trait TableMem {
    /// A zeroed page for a new table.
    fn alloc(&mut self) -> Option<u64>;
    fn read(&self, pa: u64) -> u64;
    fn write(&mut self, pa: u64, v: u64);
}

pub fn index(va: u64, level: u32) -> u64 {
    va >> (12 + 9 * level) & 0x1FF
}

fn descend<M: TableMem>(m: &mut M, table: u64, i: u64, user: u64) -> Option<u64> {
    let e = m.read(table + i * 8);
    if e & P != 0 {
        return (e & PS == 0).then_some(e & ADDR);
    }
    let t = m.alloc()?;
    m.write(table + i * 8, t | P | W | user);
    Some(t)
}

/// Map one 4 KiB page. Fails if tables run out or something is in the way.
pub fn map_4k<M: TableMem>(m: &mut M, root: u64, va: u64, pa: u64, flags: u64) -> Option<()> {
    let mut t = root;
    for level in [3, 2, 1] {
        t = descend(m, t, index(va, level), flags & U)?;
    }
    let slot = t + index(va, 0) * 8;
    if m.read(slot) & P != 0 {
        return None;
    }
    m.write(slot, pa | flags | P);
    Some(())
}

/// Map `[0, top)` at [`abi::PHYSMAP`] (never executable) using 2 MiB pages,
/// and share the same lower tables as an executable identity map, which the
/// loader needs for the instant between loading CR3 and entering the kernel.
pub fn map_physmap<M: TableMem>(m: &mut M, root: u64, top: u64) -> Option<()> {
    const T512: u64 = G1 * 512;
    for p4 in 0..top.div_ceil(T512) {
        let pdpt = m.alloc()?;
        m.write(root + p4 * 8, pdpt | P | W);
        m.write(root + (256 + p4) * 8, pdpt | P | W | NX);
        for p3 in 0..512 {
            let base = p4 * T512 + p3 * G1;
            if base >= top {
                break;
            }
            let pd = m.alloc()?;
            m.write(pdpt + p3 * 8, pd | P | W);
            for p2 in 0..512 {
                m.write(pd + p2 * 8, base + p2 * M2 | P | W | PS | G);
            }
        }
    }
    Some(())
}

pub fn translate<M: TableMem>(m: &M, root: u64, va: u64) -> Option<u64> {
    let mut t = root;
    for level in [3, 2, 1, 0] {
        let e = m.read(t + index(va, level) * 8);
        if e & P == 0 {
            return None;
        }
        if level == 0 || e & PS != 0 {
            let span = (1u64 << (12 + 9 * level)) - 1;
            return Some((e & ADDR & !span) | (va & span));
        }
        t = e & ADDR;
    }
    None
}
