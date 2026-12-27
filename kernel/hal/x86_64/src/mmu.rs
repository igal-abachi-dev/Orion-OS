//! Private four-level Q35 page tables. Only explicit RAM, image and
//! module frames enter the direct map. The diagnostic display is separate.
use super::{
    handoff::{self, State},
    serial,
};
use core::arch::{asm, x86_64::__cpuid};
type Result<T> = core::result::Result<T, &'static str>;
pub(crate) mod user;
pub use user::start_user;
const PAGE: u64 = 4096;
const HUGE: u64 = 512 * PAGE;
const PS: u64 = 128;
const MASK: u64 = 0x000f_ffff_ffff_f000;
const NX: u64 = 1 << 63;
const RW: u64 = NX | 3;
const RO: u64 = NX | 1;
const RX: u64 = 1;
/// PAT entry three (PCD and PWT set) must designate uncacheable memory.
enum DeviceAccess {
    Uncached,
}
impl DeviceAccess {
    fn flags(self) -> Result<u64> {
        if __cpuid(1).edx & (1 << 16) == 0 {
            return Err("missing PAT");
        }
        let low: u32;
        // SAFETY: CPL0 and CPUID.PAT checked. Read IA32_PAT without changing it.
        unsafe {
            asm!("rdmsr",in("ecx")0x277u32,out("eax")low,out("edx")_,options(nostack));
        }
        if low >> 24 != 0 {
            return Err("PAT3 not UC");
        }
        Ok(RW | 0x18)
    }
}
const N: usize = 640;
#[repr(align(4096))]
struct Arena([[u64; 512]; N]);
static mut ARENA: Arena = Arena([[0; 512]; N]);
#[cfg(feature = "lab")]
use core::sync::atomic::{AtomicU64, Ordering};
#[cfg(feature = "lab")]
static PROBE: AtomicU64 = AtomicU64::new(0);

// SAFETY: Page boundaries defined by x86.ld, used only for addresses.
unsafe extern "C" {
    static __image_start: u8;
    static __ro_start: u8;
    static __rw_start: u8;
    static __stack_guard: u8;
    static __stack_top: u8;
}
pub struct Tables {
    root: u64,
    used: usize,
    limit: u64,
}
impl Tables {
    fn index(&self, p: u64) -> Result<usize> {
        let i = p.checked_sub(self.root).ok_or("table base")? / PAGE;
        if i >= self.used as u64 || !p.is_multiple_of(PAGE) {
            return Err("table range");
        }
        Ok(i as usize)
    }
    fn slot(&self, table: u64, va: u64, shift: u32) -> Result<*mut u64> {
        let i = self.index(table)?;
        let j = ((va >> shift) & 511) as usize;
        // SAFETY: index and masked page offset are in the aligned arena. No
        // references to this storage exist once hardware can update A/D bits.
        Ok(unsafe { (&raw mut ARENA.0).cast::<u64>().add(i * 512 + j) })
    }
    fn load(&self, t: u64, a: u64, s: u32) -> Result<u64> {
        let p = self.slot(t, a, s)?;
        // SAFETY: Aligned initialized arena slot, BSP only. Observe hardware updates.
        Ok(unsafe { p.read_volatile() })
    }
    fn store(&mut self, t: u64, a: u64, s: u32, v: u64) -> Result<()> {
        let p = self.slot(t, a, s)?;
        // SAFETY: Unique masked BSP owns this table. All callers validate the
        // child address and permissions before publishing a full aligned word.
        unsafe {
            p.write_volatile(v);
        }
        Ok(())
    }
    fn next(&mut self) -> Result<u64> {
        if self.used == N {
            return Err("table capacity");
        }
        let p = self.root + self.used as u64 * PAGE;
        self.used += 1;
        Ok(p)
    }
    fn map(&mut self, va: u64, pa: u64, flags: u64) -> Result<()> {
        let size = if flags & PS != 0 { HUGE } else { PAGE };
        let leaf = if size == HUGE { 21 } else { 12 };
        if va < 0xffff800000000000
            || !va.is_multiple_of(size)
            || !pa.is_multiple_of(size)
            || pa >= self.limit
        {
            return Err("mapping bounds");
        }
        let mut t = self.root;
        for s in [39, 30, 21] {
            if s == leaf {
                break;
            }
            let v = self.load(t, va, s)?;
            if v & PS != 0 {
                return Err("large leaf overlap");
            }
            if v == 0 {
                let child = self.next()?;
                self.store(t, va, s, child | 3)?;
                t = child;
            } else {
                t = v & MASK;
            }
        }
        if self.load(t, va, leaf)? != 0 {
            return Err("mapping overlap");
        }
        self.store(t, va, leaf, pa | flags)
    }
    fn walk(&self, a: u64) -> Result<u64> {
        let mut t = self.root;
        for s in [39, 30, 21] {
            let v = self.load(t, a, s)?;
            if s == 21 && v & PS != 0 {
                if v & !(MASK & !(HUGE - 1) | 0x60) != (RO | PS) {
                    return Err("large leaf permissions");
                }
                return Ok((v & MASK) | (a & (HUGE - PAGE)) | RO);
            }
            if v & 0x87 != 3 || v & NX != 0 {
                return Err("parent permissions");
            }
            t = v & MASK;
        }
        Ok(self.load(t, a, 12)? & !0x60)
    }
}
fn inspect(t: &Tables, state: &State, pc: u64, sp: u64) -> Result<()> {
    let k = &raw const __image_start as u64;
    let ro = &raw const __ro_start as u64;
    let rw = &raw const __rw_start as u64;
    let guard = &raw const __stack_guard as u64;
    let ist = crate::traps::ist_guards();
    let end = &raw const __stack_top as u64;
    if !(k..ro).contains(&pc) || !(guard + PAGE..end).contains(&sp) {
        return Err("live pc/sp");
    }
    for va in (k..end).step_by(PAGE as usize) {
        let p = state.info.kernel.base.0 + (va - k);
        let guard_page = va == guard || ist.contains(&va);
        let expected = if guard_page {
            0
        } else if va < ro {
            p | RX
        } else if va < rw {
            p | RO
        } else {
            p | RW
        };
        let alias = if guard_page { 0 } else { p | RO };
        if t.walk(va)? != expected || t.walk(state.info.direct_map.0 + p)? != alias {
            return Err("walk");
        }
    }
    Ok(())
}

/// # Safety
/// Once on the masked BSP, after loader metadata has been copied. No
/// outstanding device or firmware references. Q35 uses four-level paging.
pub unsafe fn activate(state: &State) -> Result<Tables> {
    let k = &raw const __image_start as u64;
    let ro = &raw const __ro_start as u64;
    let rw = &raw const __rw_start as u64;
    let guard = &raw const __stack_guard as u64;
    let ist = crate::traps::ist_guards();
    let end = &raw const __stack_top as u64;
    let phys = state.info.kernel.base.0;
    let h = state.info.direct_map.0;
    if __cpuid(0x80000000).eax < 0x80000008 || __cpuid(0x80000001).edx & (1 << 20) == 0 {
        return Err("nx unavailable");
    }
    let width = __cpuid(0x80000008).eax & 255;
    if !(32..=52).contains(&width)
        || !phys.is_multiple_of(PAGE)
        || state.info.kernel.bytes != end - k
        || phys + end.wrapping_sub(k) > 1 << width
    {
        return Err("physical bounds");
    }
    let root = phys + ((&raw const ARENA) as u64 - k);
    let mut t = Tables {
        root,
        used: 1,
        limit: 1 << width,
    };
    for va in (k..end).step_by(PAGE as usize) {
        if va == guard || ist.contains(&va) {
            continue;
        }
        let pa = phys + (va - k);
        t.map(
            va,
            pa,
            if va < ro {
                RX
            } else if va < rw {
                RO
            } else {
                RW
            },
        )?;
        t.map(h.checked_add(pa).ok_or("alias overflow")?, pa, RO)?;
    }
    // Lab-only RO/NX alias of the first text frame for the CPL3
    // permission probe. The live instruction address stays private.
    #[cfg(feature = "lab")]
    if handoff::stage() == 9 && k != 0xffff_ffff_8000_0000 {
        t.map(0xffff_ffff_8000_0000, phys, RO)?;
    }
    // A read-only direct map avoids a writable alias when a frame later
    // becomes executable. The frame zeroing path must obtain a write lease.
    for r in &state.spans[..state.info.range_count as usize] {
        let stop = r.end().map_err(|_| "span")?;
        for (p, len) in
            quartz_core::mem::ram_leaves(h, r.base.0, stop).map_err(|_| "direct overflow")?
        {
            let va = h + p;
            t.map(va, p, if len == HUGE { RO | PS } else { RO })?;
            if t.walk(va + (len - PAGE))? != ((p + (len - PAGE)) | RO) {
                return Err("direct walk");
            }
        }
    }
    let archive = state.info.archive;
    for p in (archive.base.0..archive.end().map_err(|_| "archive span")?).step_by(4096) {
        t.map(h.checked_add(p).ok_or("archive overflow")?, p, RO)?;
    }
    // Preserve only whole pages inside the verified type-7 display range.
    // This kernel-only window is disjoint from RAM and never executable.
    if let Some(f) = state.platform.display {
        let flags = DeviceAccess::Uncached.flags()?;
        let start = f
            .memory
            .base
            .0
            .checked_next_multiple_of(PAGE)
            .ok_or("display base")?;
        let end = f.memory.end().map_err(|_| "display size")? & !(PAGE - 1);
        for p in (start..end).step_by(PAGE as usize) {
            let va = 0xffff_ff00_0000_0000u64
                .checked_add(p - start)
                .ok_or("display overflow")?;
            t.map(va, p, flags)?;
            if t.walk(va)? != p | flags {
                return Err("display permissions");
            }
        }
    }
    let (pc, sp, cr4, flags): (u64, u64, u64, u64);
    // SAFETY: CPL0 snapshot of live machine state. pushfq/pop balance exactly.
    unsafe {
        asm!("lea {},[rip]","mov {},rsp","mov {},cr4","pushfq","pop {}",out(reg)pc,out(reg)sp,out(reg)cr4,out(reg)flags);
    }
    if cr4 & ((1 << 12) | (1 << 17)) != 0 || flags & 512 != 0 {
        return Err("paging mode");
    }
    inspect(&t, state, pc, sp)?;
    let (active, cr0, efer): (u64, u64, u32);
    // SAFETY: NX supported above. Both roots cover the executing image, BSP
    // and IST stacks and descriptors. Clearing PGE flushes global aliases.
    // No references to old loader data survive. Preserve other control bits.
    unsafe {
        asm!(
 "mov ecx,0xc0000080","rdmsr","or eax,0x800","wrmsr","rdmsr","mov {e:e},eax",
 "mov rax,cr0","or rax,0x10000","mov cr0,rax",
 "mov rax,cr4","and rax,-129","mov cr4,rax",
 "mov cr3,{root}","mov {active},cr3","mov {wp},cr0",
 root=in(reg)root,active=out(reg)active,wp=out(reg)cr0,e=out(reg)efer,
 out("rax") _,out("rcx") _,out("rdx") _);
    }
    if active != root || cr0 & 65536 == 0 || efer & 2048 == 0 {
        return Err("paging controls");
    }
    inspect(&t, state, pc, sp)?;
    serial::line(format_args!("[QZ:MMU] rx ro-nx rw-nx wp"));
    #[cfg(not(feature = "lab"))]
    {
        Ok(t)
    }
    #[cfg(feature = "lab")]
    {
        let addr = match handoff::fault() {
            12 => {
                // SAFETY: Lab BSP with the IDT installed and private stack
                // guards verified. Both software vectors terminate the run.
                unsafe {
                    asm!("int 2");
                }
                return Err("IST probe escaped");
            }
            5 => guard,
            6 => h + phys,
            _ => return Ok(t),
        };
        PROBE.store(addr, Ordering::SeqCst);
        // SAFETY: Dedicated negative runs only, unmapped guard or write-protected
        // text alias confirmed by the hardware walk. #PF halts on this BSP.
        unsafe {
            if addr == guard {
                asm!("mov rax,[{}]",in(reg)addr,out("rax") _);
            } else {
                asm!("mov byte ptr [{}],0",in(reg)addr);
            }
        }
        Err("probe escaped")
    }
}
#[cfg(feature = "lab")]
pub fn probe_fault(error: u64) -> bool {
    let expected = PROBE.swap(0, Ordering::SeqCst);
    if expected == 0 {
        return false;
    }
    let cr2: u64;
    // SAFETY: CPL0 #PF gate with no nested fault.
    unsafe {
        asm!("mov {},cr2",out(reg)cr2);
    }
    if cr2 != expected {
        return false;
    }
    let name = match (handoff::fault(), error) {
        (5, 0) => "guard",
        (6, 3) => "alias",
        (7, 0) => "unmapped",
        _ => return false,
    };
    serial::line(format_args!("[QZ:PROBE] {name} error={error}"));
    true
}
