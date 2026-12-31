//! One BSP, one live kernel continuation. The scheduler switches threads without PCIDs.
use super::TSS;
use core::arch::{asm, global_asm, x86_64::__cpuid};
use core::sync::atomic::{AtomicU8, Ordering};
use quartz_abi::Error;
static POLICY: AtomicU8 = AtomicU8::new(0);
#[cfg(feature = "lab")]
static TRANSITIONS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
#[cfg(feature = "lab")]
pub(crate) fn counters() -> (u64, u8) {
    (
        TRANSITIONS.load(Ordering::Relaxed),
        POLICY.load(Ordering::Acquire),
    )
}
static SELECTOR: u16 = 16;
pub use super::frame::Frame;
pub const SYSCALL: u64 = 256;
impl Frame {
    /// # Safety
    /// Only after install on masked BSP. For frames passing the structural
    /// checks, caller verifies executable PC, private user stack and active
    /// address space. No outstanding kernel borrows of user memory.
    pub unsafe fn enter(&mut self) -> Result<(), Error> {
        if !self.valid() {
            return Err(Error::Invalid);
        }
        #[cfg(feature = "lab")]
        TRANSITIONS.fetch_add(1, Ordering::Relaxed);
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
/// Masked BSP, after install, with only validated CPL3 selectors and TLS.
pub(super) unsafe fn segments([ds, es, fs, gs]: [u16; 4], tls: u64) {
    // SAFETY: Fixed GDT, no LDT. The stubs use GS only after the kernel
    // anchor is restored. User GS is flat and user FSGSBASE stays disabled.
    unsafe {
        asm!("mov ds,{0:x}","mov es,{1:x}","mov fs,{2:x}","mov gs,{3:x}",
             in(reg)ds,in(reg)es,in(reg)fs,in(reg)gs,options(nostack));
        write(0xc0000101, (&raw mut LOCAL.0) as u64);
        write(0xc0000102, 0);
        write(0xc0000100, tls);
    }
}
#[cfg(not(feature = "lab"))]
pub(crate) fn qualified() -> bool {
    let max = __cpuid(0).eax;
    if max < 1 {
        return false;
    }
    let controls = quartz_boot::speculation::detect(|leaf| {
        let r = core::arch::x86_64::__cpuid_count(leaf, 0);
        [r.eax, r.ebx, r.ecx, r.edx]
    });
    let edx = if max >= 7 {
        core::arch::x86_64::__cpuid_count(7, 0).edx
    } else {
        0
    };
    quartz_boot::speculation::shared_root_allowed(controls.vendor, __cpuid(1).eax, edx, || {
        let (lo, hi): (u32, u32);
        // SAFETY: CPL0. Policy invokes this closure only for Intel with
        // CPUID.7.0:EDX[29] advertising IA32_ARCH_CAPABILITIES.
        unsafe {
            asm!("rdmsr",in("ecx")0x10au32,out("eax")lo,out("edx")hi,options(nostack));
        }
        (u64::from(hi) << 32) | u64::from(lo)
    })
}
/// # Safety
/// BSP only, interrupts masked, GDT, TSS and IDT installed.
pub(crate) unsafe fn install() -> Result<super::xstate::Cpu, Error> {
    if __cpuid(0x80000001).edx & (1 << 11) == 0 {
        return Err(Error::Unsupported);
    }
    let umip = if __cpuid(0).eax >= 7 && core::arch::x86_64::__cpuid_count(7, 0).ecx & 4 != 0 {
        1u64 << 11
    } else {
        0
    };
    let controls = quartz_boot::speculation::detect(|leaf| {
        let r = core::arch::x86_64::__cpuid_count(leaf, 0);
        [r.eax, r.ebx, r.ecx, r.edx]
    });
    let mask = controls.mask;
    POLICY.store(mask, Ordering::Release);
    let (cr4, cr0): (u64, u64);
    // SAFETY: CPUID confirms SYSCALL. Disable user FSGSBASE, initialize the
    // paired GS bases, mask unsafe flags before any SYSCALL entry instruction.
    unsafe {
        // No FP/SIMD in the freestanding kernel. TS and MP also trap WAIT.
        // Each validated XSAVE transition temporarily clears TS.
        asm!("mov rax,cr4","and rax,-65793","or rax,516","or rax,{umip}","mov cr4,rax",
        "mov rax,cr0","or rax,10","mov cr0,rax","mov {a},cr4","mov {b},cr0",
        umip=in(reg)umip,a=out(reg)cr4,b=out(reg)cr0,out("rax")_);
        write(0xc0000101, (&raw mut LOCAL.0) as u64);
        write(0xc0000102, 0);
        write(0xc0000081, (0x23 << 48) | (8 << 32));
        write(0xc0000082, qz_syscall as *const () as u64);
        write(0xc0000084, 0x47700);
        asm!("rdmsr","or eax,1","wrmsr",in("ecx")0xc0000080u32,out("eax")_,out("edx")_);
    }
    if cr0 & 10 != 10 || cr4 & (umip | 516 | 1 << 16 | 1 << 8) != (umip | 516) {
        return Err(Error::Denied);
    }
    // SAFETY: Masked BSP, TS/MP confirmed above.
    let cpu = unsafe { super::xstate::install()? };
    #[cfg(feature = "lab")]
    if matches!(crate::handoff::fault(), 13..=15) {
        crate::serial::line(format_args!(
            "[QZ:VENDOR] {:?} policy={mask}",
            controls.vendor
        ));
    }
    #[cfg(feature = "lab")]
    if crate::handoff::fault() == 11 {
        if __cpuid(1).edx & (1 << 4) == 0 {
            return Err(Error::Unsupported);
        }
        // SAFETY: CPL0 on masked BSP. Sample only advertised controls.
        // The lab helper uses caller-saved registers and a balanced return.
        let ticks = unsafe { qz_sample() };
        if ticks == 0 {
            return Err(Error::Invalid);
        }
        crate::serial::line(format_args!(
            "[QZ:CPU] tsd pce-off policy={mask} ticks64={ticks}"
        ));
    }
    Ok(cpu)
}
#[cfg(feature = "lab")]
// SAFETY: Matched by the lab-only qz_sample assembly using the SysV ABI.
unsafe extern "C" {
    fn qz_sample() -> u64;
}
// SAFETY: The trap assembly and this frame use exactly the register order
// in vectors.S. A guarded kernel stack holds the suspended caller, TSS.RSP0
// and kernel GS point just below its saved state. No Rust call on user SP.
// The boot CPU advertises every optional MSR and buffer clear operation.
// The memory selector is the installed writable kernel data segment.
global_asm!(include_str!("ring.S"),tss=sym TSS,policy=sym POLICY,selector=sym SELECTOR, lab=const cfg!(feature="lab") as u8);

#[cfg(feature = "lab")]
// SAFETY: Fixed-size, position-independent user code in read-only storage.
// Never executed at CPL0. Only its bytes are copied into a sealed user page.
global_asm!(include_str!("context.S"));
#[cfg(feature = "lab")]
pub(crate) fn probe() -> &'static [u8] {
    // SAFETY: context.S pads the immutable probe to precisely 384 bytes.
    unsafe extern "C" {
        static qz_context_probe: [u8; 384];
    }
    // SAFETY: Immutable linked data, valid for the entire boot.
    unsafe { &qz_context_probe }
}
