//! Freestanding thread bootstrap. No environment or implicit handles.
#![no_std]
use core::alloc::Layout;
use quartz_abi::wire::Bootstrap;
pub mod mutation;

/// A future error must reach the caller without truncation or an implicit retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallError {
    Known(quartz_abi::Error),
    Other(u64),
    /// The reply committed. Only the following receive failed.
    AfterReply(u64),
}
impl From<quartz_abi::Error> for CallError {
    fn from(error: quartz_abi::Error) -> Self {
        Self::Known(error)
    }
}
impl CallError {
    pub fn status(word: u64) -> Result<(), Self> {
        if word == 0 {
            return Ok(());
        }
        Err(match quartz_abi::Error::try_from(word) {
            Ok(e) => Self::Known(e),
            Err(_) => Self::Other(word),
        })
    }
}

pub struct Heap<'a> {
    free: &'a mut [u8],
}
impl<'a> Heap<'a> {
    pub fn new(bytes: &'a mut [u8]) -> Self {
        Self { free: bytes }
    }
    pub fn allocate(&mut self, layout: Layout) -> Option<&'a mut [u8]> {
        let skip = self.free.as_ptr().align_offset(layout.align());
        let end = skip.checked_add(layout.size())?;
        if end > self.free.len() || layout.size() == 0 {
            return None;
        }
        let (chunk, rest) = core::mem::take(&mut self.free).split_at_mut(end);
        self.free = rest;
        Some(&mut chunk[skip..])
    }
}
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[repr(C, align(4096))]
struct Storage([u8; 4096]);
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut HEAP: Storage = Storage([0; 4096]);

/// Explicit per-thread state, passed to the application without globals.
/// TLS and heap allocations expire with this thread's entry callback.
/// ```compile_fail
/// fn leak(t: orion_rt::Thread<'_>) -> &'static mut [u8;4096] { t.tls }
/// ```
/// ```compile_fail
/// fn leak(mut t: orion_rt::Thread<'_>) -> &'static mut [u8] {
///     t.heap.allocate(core::alloc::Layout::new::<u8>()).unwrap()
/// }
/// ```
pub struct Thread<'thread> {
    pub names: quartz_abi::launch::Names,
    #[cfg(feature = "lab")]
    pub ring: Option<&'thread [core::sync::atomic::AtomicU64]>,
    pub boot: Bootstrap,
    archive: &'static [u8],
    ipc: Option<core::ptr::NonNull<[u64; 4]>>,
    pub tls: &'thread mut [u8; 4096],
    pub heap: Heap<'thread>,
}
#[cfg(any(test, all(target_arch = "x86_64", target_os = "none")))]
fn initial_record(bytes: &[u8]) -> Result<(Bootstrap, bool), quartz_abi::Error> {
    if bytes.first() != Some(&1) {
        return Bootstrap::decode(bytes).map(|b| (b, false));
    }
    let grant = quartz_abi::launch::decode_startup(bytes)?;
    let mut record = Bootstrap::new();
    if let Some(id) = grant {
        record.count = 1;
        record.handles[0] = id.raw();
    }
    Ok((record, true))
}
impl Thread<'_> {
    /// # Safety
    /// Called once on each thread's initial entry. The loader supplies distinct aligned,
    /// immutable bootstrap and exclusive zeroed TLS pages for this thread.
    /// V1 also supplies a private zeroed heap immediately after the TLS page.
    #[cfg(all(target_arch = "x86_64", target_os = "none"))]
    unsafe fn initial(boot: u64, tls: u64) -> Self {
        if boot == 0
            || tls == 0
            || boot == tls
            || !boot.is_multiple_of(4096)
            || !tls.is_multiple_of(4096)
            || boot >= 1 << 47
            || tls >= 1 << 47
        {
            abort()
        }
        // SAFETY: Loader contract above. Read only the single bootstrap page.
        let bytes = unsafe { core::slice::from_raw_parts(boot as *const u8, 4096) };
        let mut names = quartz_abi::launch::Names::default();
        let (boot, typed) = initial_record(bytes).unwrap_or_else(|_| {
            let (me, slots) = quartz_abi::launch::Names::decode(bytes).unwrap_or_else(|_| abort());
            names = slots;
            let mut boot = Bootstrap::new();
            if let Some(id) = me {
                boot.count = 1;
                boot.handles[0] = id.raw();
            }
            (boot, true)
        });
        let storage = if quartz_abi::task::ThreadLayout::from_tls(tls).is_ok() {
            if boot.ipc_page != 0 {
                abort()
            }
            (tls + 4096) as *mut u8
        } else if typed {
            if tls != 0x801000 {
                abort()
            }
            0x802000 as *mut u8
        } else if tls != 0x801000 {
            abort()
        } else {
            (&raw mut HEAP).cast::<u8>()
        };
        // SAFETY: The initial V0 thread alone uses the BSS heap. V1 and
        // secondary threads use a separate RW page reserved beside their
        // exclusive TLS page until that thread has stopped permanently.
        let heap = Heap::new(unsafe { core::slice::from_raw_parts_mut(storage, 4096) });
        // SAFETY: The thread has exclusive access to its complete private TLS page.
        let tls = unsafe { &mut *(tls as *mut [u8; 4096]) };
        let archive = match (boot.archive_base, boot.archive_size) {
            (0, 0) => &[][..],
            (0x100_0000, n @ 1..=0x100_0000) => {
                // SAFETY: The initial loader supplies this immutable extent outside
                // every user-managed mapping. Never re-read mutable application metadata.
                unsafe { core::slice::from_raw_parts(0x100_0000 as *const u8, n as usize) }
            }
            _ => abort(),
        };
        let ipc = match boot.ipc_page {
            0 => None,
            // The kernel clears this mailbox on wait. Never hold a Rust
            // reference across that handoff.
            0x802000 => core::ptr::NonNull::new(0x802000 as *mut [u64; 4]),
            _ => abort(),
        };
        Self {
            boot,
            names,
            #[cfg(feature = "lab")]
            ring: None,
            tls,
            heap,
            archive,
            ipc,
        }
    }
    pub fn archive(&self) -> &'static [u8] {
        self.archive
    }
    pub fn heartbeat(&mut self, words: [u64; 4]) {
        let page = self.ipc.unwrap_or_else(|| abort()).as_ptr();
        // SAFETY: Exclusive validated IPC storage. Publish before the next syscall.
        unsafe { core::ptr::write_volatile(page, words) }
    }
}
#[cfg(target_arch = "x86_64")]
pub fn abort() -> ! {
    // SAFETY: Terminal invalid-opcode trap, no memory or stack access.
    unsafe {
        core::arch::asm!("ud2", options(noreturn, nostack));
    }
}
#[cfg(not(target_arch = "x86_64"))]
pub fn abort() -> ! {
    loop {
        core::hint::spin_loop()
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub mod calls;
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[cfg(feature = "lab")]
pub fn prove_entry(boot: &Bootstrap, scenario: u64) {
    use quartz_abi::{Error, Syscall};
    let (status, a, b, c, d, e, f): (u64, u64, u64, u64, u64, u64, u64);
    // SAFETY: Observe the hardware selector in Ring 3. SYSCALL clobbers
    // RCX, R11 and the argument words, and preserves the user stack.
    unsafe {
        core::arch::asm!("xor edi,edi","mov di,cs","syscall",
        inout("rax")Syscall::ClockRead as u64=>status,out("rdi")a,out("rsi")b,out("rdx")c,out("r10")d,out("r8")e,out("r9")f,out("rcx")_,out("r11")_);
    }
    if status != Error::Denied as u64 || [a, b, c, d, e, f] != [0; 6] {
        abort()
    }
    if boot.ipc_page != 0 && calls::check(boot, scenario).is_err() {
        abort()
    }
    if scenario != 0 {
        return;
    }
    finish()
}
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn finish() -> ! {
    use quartz_abi::Syscall;
    // SAFETY: First syscall returned. Issue a terminal request using the
    // observed selector, with no pointers or shared Rust references.
    unsafe {
        core::arch::asm!("xor edi,edi","mov di,cs","syscall","ud2",in("rax")Syscall::ThreadExit as u64,in("rsi")0u64,in("rdx")0u64,in("r10")0u64,in("r8")0u64,in("r9")0u64,options(noreturn));
    }
}

// The loader enters only this symbol with an exclusive initial stack.
// SAFETY: Establish the SysV call frame, preserving all three loader words.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
core::arch::global_asm!(r#"
.section .text.entry,"ax"
.global _start
_start:
    cld
    and rsp,-16
    xor ebp,ebp
    call {start}
    ud2
"#,start=sym start);

/// Register the one application callback in a freestanding binary.
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        // SAFETY: Single definition with the exact runtime callback type.
        #[used]
        #[unsafe(link_section = ".rodata.identity")]
        #[unsafe(no_mangle)]
        pub static ORION_MAIN: for<'thread> fn($crate::Thread<'thread>, u64) -> ! = $main;
    };
}
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
unsafe extern "Rust" {
    static ORION_MAIN: for<'thread> fn(Thread<'thread>, u64) -> !;
}
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
unsafe extern "C" fn start(boot: u64, tls: u64, scenario: u64) -> ! {
    // SAFETY: Each initial entry has its own disjoint reserved pages.
    let thread = unsafe { Thread::initial(boot, tls) };
    #[cfg(feature = "lab")]
    let thread = {
        let mut thread = thread;
        if matches!(scenario, 0x87..=0x8a)
            && thread.boot.count == 3
            && boot == 0x800000
            && tls == 0x801000
        {
            let addr = quartz_abi::task::MAP_START + ((scenario - 0x87) % 2) * 4096;
            // Only the C2 lab launcher supplies this V0 entry tuple.
            // SAFETY: 24 aligned, zeroed pages stay RW until exit. Neither
            // side can unmap. Both images use only aligned atomic u64s.
            thread.ring = Some(unsafe {
                core::slice::from_raw_parts(
                    addr as *const core::sync::atomic::AtomicU64,
                    24 * 4096 / 8,
                )
            });
        }
        thread
    };
    // SAFETY: Each _start receives its own disjoint reserved
    // pages. The entry macro defines the sole immutable callback.
    unsafe { ORION_MAIN(thread, scenario) }
}
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    abort()
}

#[cfg(all(feature = "lab", target_arch = "x86_64", target_os = "none"))]
pub fn fault_probe(mode: u64) {
    // SAFETY: Terminal Ring 3 lab probes, using no Rust storage. SGDT
    // targets scratch within the private stack. UD2 signals a missed trap.
    unsafe {
        match mode {
            6 => core::arch::asm!("fninit", "ud2", options(noreturn)),
            7 => core::arch::asm!("xorps xmm0,xmm0", "ud2", options(noreturn)),
            9 => core::arch::asm!("rdtsc", "ud2", options(noreturn)),
            8 => core::arch::asm!("sub rsp,16", "sgdt [rsp]", "ud2", options(noreturn)),
            _ => {}
        }
    }
    if matches!(mode, 2 | 3) {
        // SAFETY: Intentional CPL3 load from the unmapped page below this
        // fixture's stack. UD2 distinguishes an unexpectedly successful load.
        unsafe {
            core::arch::asm!("mov rax,[{}]","ud2",in(reg)0x5ffe_ffffu64,options(noreturn));
        }
    }
    if mode == 4 {
        // SAFETY: A CPL3 test of the supervisor-only kernel text page in
        // Q35. There is no Rust dereference. Only a protection #PF passes.
        unsafe {
            core::arch::asm!("mov rax,[{}]","ud2",in(reg)0xffff_ffff_8000_0000u64,options(noreturn));
        }
    }
    if mode == 5 {
        // SAFETY: CPL3 in a synthetic Q35 guest, IOPL zero and no TSS
        // port grant. The CPU must raise #GP before this read can reach I/O.
        unsafe {
            core::arch::asm!("in al,0x80", "ud2", options(noreturn));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn user_b2_heap_is_bounded_and_aligned() {
        let mut storage = [0u8; 64];
        let mut h = Heap::new(&mut storage[1..]);
        let a = h.allocate(Layout::new::<u8>()).unwrap();
        assert!(h.allocate(Layout::new::<[u8; 64]>()).is_none());
        let b = h.allocate(Layout::new::<u64>()).unwrap();
        assert!((b.as_ptr() as usize).is_multiple_of(8));
        b[0] = 1;
        assert_eq!(a[0], 0);
    }
}

#[test]
fn user_e4_runtime_recognizes_both_startup_layouts() {
    let old = Bootstrap::new().encode().unwrap();
    assert!(!initial_record(&old).unwrap().1);
    for id in [None, Some(quartz_abi::CapId::new(1, 2).unwrap())] {
        let mut bytes = [0; 4096];
        bytes[..40].copy_from_slice(&quartz_abi::launch::startup(id));
        let (record, typed) = initial_record(&bytes).unwrap();
        assert!(typed);
        assert_eq!(record.count, u64::from(id.is_some()));
        assert_eq!(record.handles[0], id.map_or(0, quartz_abi::CapId::raw));
        bytes[16] = 3;
        assert!(initial_record(&bytes).is_err());
    }
}

#[test]
fn user_e10_unknown_register_status_is_lossless() {
    assert_eq!(CallError::status(0), Ok(()));
    assert_eq!(
        CallError::status(4),
        Err(CallError::Known(quartz_abi::Error::Busy))
    );
    for code in [10, 17, 1 << 63, u64::MAX] {
        assert_eq!(CallError::status(code), Err(CallError::Other(code)));
    }
}

/// Busy rendezvous for the single-CPU preemption probe. Neither participant
/// can finish without a timer interrupt while both have live register state.
#[cfg(all(feature = "lab", target_arch = "x86_64", target_os = "none"))]
pub fn preemption_probe(peer: &core::sync::atomic::AtomicU64, round: u64, tag: u64) {
    // SAFETY: The shared aligned AtomicU64 outlives this loop. An aligned
    // x86 load supplies acquire ordering. FS addresses this worker's live
    // TLS page. R12 and flags are clobbered, no memory is written.
    unsafe {
        core::arch::asm!(
            "mov r12, {tag}",
            "2:",
            "cmp r12, {tag}",
            "jne 3f",
            "cmp qword ptr fs:[16], r12",
            "jne 3f",
            "cmp qword ptr [{peer}], {round}",
            "jae 4f",
            "pause",
            "jmp 2b",
            "3:","ud2",
            "4:",
            tag=in(reg)tag,peer=in(reg)peer.as_ptr(),round=in(reg)round,
            out("r12") _,options(nostack)
        )
    }
}
#[cfg(all(feature = "lab", target_arch = "x86_64", target_os = "none"))]
pub fn worker_guard_probe(layout: quartz_abi::task::ThreadLayout) -> ! {
    // SAFETY: Terminal lab read of a reserved lower guard. No Rust pointer
    // is formed. Unexpected success immediately raises a distinct #UD.
    unsafe {
        core::arch::asm!("mov al,byte ptr [{}]","ud2",in(reg)layout.stack()-0x10001,options(noreturn,nostack))
    }
}
