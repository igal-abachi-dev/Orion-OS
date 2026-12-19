//! One BSP, one live kernel continuation. No scheduler or PCIDs yet.
use super::TSS;
use core::arch::{asm, global_asm, x86_64::__cpuid};
use quartz_abi::Error;
const CS: u64 = 0x33;
const SS: u64 = 0x2b;
pub const SYSCALL: u64 = 256;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Frame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error: u64,
    pub pc: u64,
    pub cs: u64,
    pub flags: u64,
    pub sp: u64,
    pub ss: u64,
}
const _: () =
    assert!(core::mem::size_of::<Frame>() == 176 && core::mem::offset_of!(Frame, vector) == 120);
impl Frame {
    pub fn new(pc: u64, sp: u64, boot: u64, tls: u64) -> Self {
        Self {
            pc,
            sp,
            cs: CS,
            ss: SS,
            flags: 2,
            rdi: boot,
            rsi: tls,
            ..Self::default()
        }
    }
    pub(crate) fn valid(&self) -> bool {
        self.cs == CS
            && self.ss == SS
            && (4096..1 << 47).contains(&self.pc)
            && (4096..1 << 47).contains(&self.sp)
            && self.flags & 2 != 0
            && self.flags & !0x8d7 == 0
    }
    /// # Safety
    /// Only after install on masked BSP. For frames passing the structural
    /// checks, caller verifies executable PC, private user stack and active
    /// address space. No outstanding kernel borrows of user memory.
    pub unsafe fn enter(&mut self) -> Result<(), Error> {
        if !self.valid() {
            return Err(Error::Invalid);
        }
        // SAFETY: Checked selectors, low canonical return PC/SP and arithmetic
        // flags only. All 22 words initialized, continuation lives until a trap.
        unsafe {
            qz_enter(self);
        }
        Ok(())
    }
}
#[repr(align(16))]
struct Local([u64; 2]);
static mut LOCAL: Local = Local([0; 2]);
// SAFETY: User assembly returns to the saved SysV call frame exactly once.
unsafe extern "C" {
    fn qz_enter(f: *mut Frame);
    fn qz_syscall();
}
// SAFETY: CPL0 only, on masked BSP after verifying CPUID and MSR support.
unsafe fn write(msr: u32, value: u64) {
    // SAFETY: Private callers supply only the architectural MSRs below.
    unsafe {
        asm!("wrmsr",in("ecx")msr,in("eax")value as u32,in("edx")(value>>32)as u32,options(nostack));
    }
}
/// # Safety
/// BSP only, interrupts masked, GDT, TSS and IDT installed.
pub unsafe fn install() -> Result<(), Error> {
    if __cpuid(0x80000001).edx & (1 << 11) == 0 {
        return Err(Error::Unsupported);
    }
    let umip = if __cpuid(0).eax >= 7 && core::arch::x86_64::__cpuid_count(7, 0).ecx & 4 != 0 {
        1u64 << 11
    } else {
        0
    };
    let (cr4, cr0): (u64, u64);
    // SAFETY: CPUID confirms SYSCALL. Disable user FSGSBASE, initialize the
    // paired GS bases, mask unsafe flags before any SYSCALL entry instruction.
    unsafe {
        // No FP/SIMD in the freestanding kernel. TS and MP also trap WAIT.
        // Keep TS set across all user entries until extended state is saved.
        asm!("mov rax,cr4","and rax,-65537","or rax,512","or rax,{umip}","mov cr4,rax",
        "mov rax,cr0","or rax,10","mov cr0,rax","mov {a},cr4","mov {b},cr0",
        umip=in(reg)umip,a=out(reg)cr4,b=out(reg)cr0,out("rax")_);
        write(0xc0000101, (&raw mut LOCAL.0) as u64);
        write(0xc0000102, 0);
        write(0xc0000081, (0x23 << 48) | (8 << 32));
        write(0xc0000082, qz_syscall as *const () as u64);
        write(0xc0000084, 0x47700);
        asm!("rdmsr","or eax,1","wrmsr",in("ecx")0xc0000080u32,out("eax")_,out("edx")_);
    }
    if cr0 & 10 != 10 || cr4 & (umip | 512 | 1 << 16) != (umip | 512) {
        return Err(Error::Denied);
    }
    Ok(())
}
// SAFETY: The trap assembly and this frame use exactly the register order
// in vectors.S. A guarded kernel stack holds the suspended caller, TSS.RSP0
// and kernel GS point just below its saved state. No Rust call on user SP.
global_asm!(include_str!("ring.S"),tss=sym TSS);
