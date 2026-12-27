//! BSP exception and privilege transition boundary.
pub(crate) mod entry;
mod frame;
pub mod ring;
pub(crate) mod xstate;
use super::{halt, serial};
use core::arch::{asm, global_asm};
#[cfg(feature = "lab")]
use core::sync::atomic::{AtomicBool, Ordering};

// SAFETY: Stubs normalize the 64-bit hardware stack, save all integer
// registers, align to SysV, clear DF and restore the interrupted context.
// The kernel target has neither floating point nor a red zone.
global_asm!(include_str!("vectors.S"),handler=sym handler);
// SAFETY: Read-only array of aligned code addresses defined in vectors.S.
unsafe extern "C" {
    static __image_start: u8;
    static __df_guard: u8;
    static __df_top: u8;
    static __nmi_guard: u8;
    static __nmi_top: u8;
    static __mc_guard: u8;
    static __mc_top: u8;
    static qz_vectors: [u64; 34];
}

#[repr(C, packed)]
struct Descriptor {
    limit: u16,
    base: u64,
}
static mut GDT: [u64; 7] = [
    0,
    0x00af9a000000ffff,
    0x00cf92000000ffff,
    0,
    0,
    0x00cff2000000ffff,
    0x00affa000000ffff,
];
static mut IDT: [u128; 256] = [0; 256];
static mut TSS: [u8; 104] = [0; 104];
#[cfg(feature = "lab")]
static RETURNED: AtomicBool = AtomicBool::new(false);

pub(crate) fn ist_guards() -> [u64; 3] {
    [
        &raw const __df_guard as u64,
        &raw const __nmi_guard as u64,
        &raw const __mc_guard as u64,
    ]
}
fn ist_tops() -> [u64; 3] {
    [
        &raw const __df_top as u64,
        &raw const __nmi_top as u64,
        &raw const __mc_top as u64,
    ]
}
fn gate(addr: u64, ist: u8) -> u128 {
    u128::from(addr & 0xffff)
        | 8 << 16
        | u128::from(ist) << 32
        | 0x8e << 40
        | u128::from(addr >> 16) << 48
}

/// # Safety
/// Call once from the Q35 BSP at CPL0, interrupts disabled, before any AP release.
pub unsafe fn install() {
    let gdt = Descriptor {
        limit: 55,
        base: (&raw const GDT) as u64,
    };
    let idt = Descriptor {
        limit: 4095,
        base: (&raw const IDT) as u64,
    };
    let tss = (&raw mut TSS).cast::<u8>();
    let base = tss as u64;
    // SAFETY: Exclusive BSP initialization. All descriptors and three 16 KiB
    // emergency stacks are pinned kernel storage. The architected TSS IST1–3
    // and I/O map offsets fit 104 bytes. The GDT remains writable for LTR.
    unsafe {
        let guards = ist_guards();
        let tops = ist_tops();
        for (i, top) in tops.into_iter().enumerate() {
            if !guards[i].is_multiple_of(4096)
                || top.checked_sub(guards[i]) != Some(4096 + 16384)
                || (i > 0 && guards[i] < tops[i - 1])
            {
                halt();
            }
            tss.add(36 + 8 * i).cast::<u64>().write_unaligned(top);
        }
        tss.add(102).cast::<u16>().write_unaligned(104);
        GDT[3] = 103 | ((base & 0xffffff) << 16) | (0x89 << 40) | ((base >> 24 & 255) << 56);
        GDT[4] = base >> 32;
        for (i, pc) in qz_vectors.iter().enumerate() {
            let vector = match i {
                32 => 48,
                33 => 255,
                _ => i,
            };
            IDT[vector] = gate(
                *pc,
                match i {
                    8 => 1,
                    2 => 2,
                    18 => 3,
                    _ => 0,
                },
            );
            #[cfg(feature = "lab")]
            if vector == 255 && crate::handoff::fault() == 23 {
                // Inject a spurious interrupt from the scheduler fixture.
                IDT[vector] |= 3 << 45;
            }
            #[cfg(feature = "lab")]
            if i == 3 && matches!(crate::handoff::fault(), 19..=22 | 24..=26) {
                // Only the isolated context test may issue INT3 from CPL3.
                IDT[vector] |= 3 << 45;
            }
        }
    }
    // SAFETY: The tables built above contain valid 64-bit descriptors and
    // present gates. Reload CS with a balanced far return. Only selector
    // 0x18 is a TSS, with an out-of-limit I/O bitmap. IF remains clear.
    unsafe {
        asm!("lgdt [{gd}]","push 8","lea rax,[rip+2f]","push rax","retfq","2:",
    "mov ax,16","mov ds,ax","mov es,ax","mov ss,ax","mov ax,24","ltr ax",
    "lidt [{id}]",gd=in(reg)&gdt,id=in(reg)&idt,out("rax") _);
        #[cfg(feature = "lab")]
        asm!("int3");
    }
    // SAFETY: The BSP owns the just-installed tables with interrupts
    // masked. Read packed IST fields unaligned and check the live IDT/TR.
    unsafe {
        let mut installed = Descriptor { base: 0, limit: 0 };
        let tr: u16;
        asm!("sidt [{}]", "str {:x}",in(reg)&mut installed,out(reg)tr,options(nostack,preserves_flags));
        if installed.base != idt.base || installed.limit != idt.limit || tr != 0x18 {
            halt();
        }
        for (i, vector) in [8, 2, 18].into_iter().enumerate() {
            if (IDT[vector] >> 32) & 7 != (i + 1) as u128
                || tss.add(36 + 8 * i).cast::<u64>().read_unaligned() != ist_tops()[i]
            {
                halt();
            }
        }
    }
    #[cfg(feature = "lab")]
    if !RETURNED.load(Ordering::Relaxed) {
        halt();
    }
    #[cfg(feature = "lab")]
    serial::line(format_args!("[QZ:RESUME]"));
    #[cfg(feature = "lab")]
    if super::handoff::fault() == 2 {
        // SAFETY: This lab-only faulting instruction addresses page zero, unmapped
        // by base 5. The installed #PF handler never returns. No Rust dereference.
        unsafe {
            asm!("xor eax,eax","mov rax,[rax]",out("rax") _);
        }
        halt()
    }
}
extern "C" fn handler(vector: u64, error: u64, rip: u64) {
    #[cfg(feature = "lab")]
    if super::handoff::fault() == 12 && matches!(vector, 2 | 18) {
        let sp: u64;
        // SAFETY: Only sample RSP, never dereference the captured word.
        unsafe {
            asm!("mov {},rsp",out(reg)sp,options(nomem,nostack,preserves_flags));
        }
        let i = if vector == 2 { 1 } else { 2 };
        if !(ist_guards()[i] + 4096..ist_tops()[i]).contains(&sp) {
            halt();
        }
        if vector == 2 {
            serial::line(format_args!("[QZ:IST] nmi stack"));
            // SAFETY: Only in the dedicated lab run at CPL0 with verified
            // IST3. Vector 18 takes no error code and never returns.
            unsafe {
                asm!("int 18");
            }
        } else {
            serial::line(format_args!("[QZ:IST] nested machine-check stack"));
        }
        halt()
    }
    if vector == 255 {
        return;
    }
    if vector == 48 {
        super::timer::interrupt(error);
        return;
    }
    #[cfg(feature = "lab")]
    if vector == 3 && !RETURNED.swap(true, Ordering::Relaxed) {
        serial::line(format_args!("[QZ:TRAP] vector=3"));
        return;
    }
    #[cfg(feature = "lab")]
    if vector == 14 && super::mmu::probe_fault(error) {
        halt();
    }
    let pc = rip.wrapping_sub((&raw const __image_start) as u64);
    serial::line(format_args!(
        "[QZ:FAULT] vector={vector} pc=+{pc:x} error={error:x}"
    ));
    halt()
}
