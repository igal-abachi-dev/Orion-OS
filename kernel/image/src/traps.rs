//! BSP exception and privilege transition boundary.
pub mod ring;
use super::{halt, serial};
use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicBool, Ordering};

// SAFETY: Stubs normalize the 64-bit hardware stack, save all integer
// registers, align to SysV, clear DF and restore the interrupted context.
// The kernel target has neither floating point nor a red zone.
global_asm!(include_str!("vectors.S"),handler=sym handler);
// SAFETY: Read-only array of aligned code addresses defined in vectors.S.
unsafe extern "C" {
    static __image_start: u8;
    static __ist_top: u8;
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
static RETURNED: AtomicBool = AtomicBool::new(false);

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
    // SAFETY: Exclusive BSP initialization. All descriptors and the 32 KiB
    // double-fault stack are pinned kernel storage. The architected TSS IST1
    // and I/O map offsets fit 104 bytes. The GDT remains writable for LTR.
    unsafe {
        let top = &raw const __ist_top;
        tss.add(36).cast::<u64>().write_unaligned(top as u64);
        // NMI has a separate stack below the DF stack, including during SWAPGS.
        tss.add(44)
            .cast::<u64>()
            .write_unaligned(top as u64 - 16384);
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
                    2 | 18 => 2,
                    _ => 0,
                },
            );
        }
    }
    // SAFETY: The tables built above contain valid 64-bit descriptors and
    // present gates. Reload CS with a balanced far return. Only selector
    // 0x18 is a TSS, with an out-of-limit I/O bitmap. IF remains clear.
    unsafe {
        asm!("lgdt [{gd}]","push 8","lea rax,[rip+2f]","push rax","retfq","2:",
    "mov ax,16","mov ds,ax","mov es,ax","mov ss,ax","mov ax,24","ltr ax",
    "lidt [{id}]","int3",gd=in(reg)&gdt,id=in(reg)&idt,out("rax") _);
    }
    if !RETURNED.load(Ordering::Relaxed) {
        halt();
    }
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
    if vector == 255 {
        return;
    }
    if vector == 48 {
        super::timer::interrupt();
        return;
    }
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
