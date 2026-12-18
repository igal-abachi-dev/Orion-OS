//! x86-64: the only place where the kernel touches hardware directly.
//!
//! Invariants everything here relies on:
//! * the kernel runs on one CPU with interrupts disabled, so `STATE` is only
//!   ever borrowed by the single active trap;
//! * all physical memory is mapped at `PHYSMAP`, supervisor-only and
//!   non-executable; user pointers are never dereferenced, they are
//!   translated and accessed through that window (SMAP is never lifted).

use crate::{console::Console, heap, rng::Rng};
use abi::{BOOT_MAGIC, BootInfo, Error, IOAPIC_VA, KSTACK_TOP, LAPIC_VA, PAGE, PHYSMAP, Result, cache, irqflag, power, prot};
use alloc::vec::Vec;
use bootcore::paging::{self, TableMem};
use core::arch::x86_64::{__cpuid, __cpuid_count, _rdtsc};
use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use kcore::{Event, FaultInfo, Frame, Frames, Hal, KERNEL_CS, KERNEL_SS, Kernel, Prot};

const VEC_TIMER: u64 = 32;
const VEC_SPURIOUS: u64 = 255;
const VEC_SYSCALL: u64 = 256;

// ---------------------------------------------------------------------------
// Primitive instructions
// ---------------------------------------------------------------------------

pub fn outb(p: u16, v: u8) {
    // SAFETY: port I/O cannot violate memory safety; callers own the device.
    unsafe { asm!("out dx, al", in("dx") p, in("al") v, options(nomem, nostack)) }
}
pub fn inb(p: u16) -> u8 {
    let v;
    // SAFETY: as above.
    unsafe { asm!("in al, dx", in("dx") p, out("al") v, options(nomem, nostack)) };
    v
}
fn port(p: u16, width: u8, out: Option<u32>) -> u32 {
    let mut v: u32 = out.unwrap_or(0);
    // SAFETY: as above; every width uses the matching register.
    unsafe {
        match (width, out) {
            (1, Some(_)) => outb(p, v as u8),
            (2, Some(_)) => asm!("out dx, ax", in("dx") p, in("ax") v as u16, options(nomem, nostack)),
            (_, Some(_)) => asm!("out dx, eax", in("dx") p, in("eax") v, options(nomem, nostack)),
            (1, None) => v = inb(p) as u32,
            (2, None) => {
                let w: u16;
                asm!("in ax, dx", in("dx") p, out("ax") w, options(nomem, nostack));
                v = w as u32;
            }
            (_, None) => asm!("in eax, dx", in("dx") p, out("eax") v, options(nomem, nostack)),
        }
    }
    v
}
unsafe fn wrmsr(msr: u32, v: u64) {
    unsafe { asm!("wrmsr", in("ecx") msr, in("eax") v as u32, in("edx") (v >> 32) as u32, options(nostack)) }
}
unsafe fn rdmsr(msr: u32) -> u64 {
    let (lo, hi): (u32, u32);
    unsafe { asm!("rdmsr", in("ecx") msr, out("eax") lo, out("edx") hi, options(nomem, nostack)) };
    (hi as u64) << 32 | lo as u64
}
fn rdtsc() -> u64 {
    // SAFETY: always available.
    unsafe { _rdtsc() }
}
unsafe fn load_cr3(root: u64) {
    unsafe { asm!("mov cr3, {}", in(reg) root, options(nostack)) }
}

// ---------------------------------------------------------------------------
// Physical memory window
// ---------------------------------------------------------------------------

fn pm(pa: u64) -> *mut u8 {
    (PHYSMAP + pa) as *mut u8
}

/// Loader-provided memory that stays allocated forever.
pub fn phys_slice(pa: u64, len: u64) -> &'static [u8] {
    if len == 0 {
        return &[];
    }
    // SAFETY: callers pass ranges from `BootInfo`, which the loader marked as
    // permanently in use and nobody writes to.
    unsafe { core::slice::from_raw_parts(pm(pa), len as usize) }
}

struct Tables<'a>(Option<&'a mut Frames>);
impl TableMem for Tables<'_> {
    fn alloc(&mut self) -> Option<u64> {
        let pa = self.0.as_mut()?.alloc().ok()?;
        // SAFETY: the frame was free, so nothing else refers to it.
        unsafe { core::ptr::write_bytes(pm(pa), 0, PAGE as usize) };
        Some(pa)
    }
    fn read(&self, pa: u64) -> u64 {
        // SAFETY: `pa` is an entry of a page table reachable from a root we own.
        unsafe { (pm(pa) as *const u64).read_volatile() }
    }
    fn write(&mut self, pa: u64, v: u64) {
        // SAFETY: as above.
        unsafe { (pm(pa) as *mut u64).write_volatile(v) }
    }
}

// ---------------------------------------------------------------------------
// Machine: the kcore hardware abstraction
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum TimerMode {
    Deadline,
    /// Local APIC timer ticks per 2^20 TSC ticks.
    OneShot(u64),
}

pub struct Machine {
    info: &'static BootInfo,
    kernel_root: u64,
    active: u64,
    tsc0: u64,
    /// Nanoseconds per TSC tick, 32.32 fixed point.
    mult: u64,
    timer: TimerMode,
    armed: u64,
    apic_id: u32,
    rng: Rng,
    has_rdrand: bool,
}

pub struct Space {
    root: u64,
}

impl Machine {
    pub fn new(info: &'static BootInfo) -> Machine {
        let kernel_root: u64;
        // SAFETY: reading CR3 is harmless; the lower half of the boot tables is
        // only the loader's identity map, which is no longer in use. Toggling
        // PGE flushes the global entries that map left behind.
        unsafe {
            asm!("mov {}, cr3", out(reg) kernel_root);
            core::ptr::write_bytes(pm(kernel_root), 0, 2048);
            let mut cr4: u64;
            asm!("mov {}, cr4", out(reg) cr4);
            cr4 &= !(1 << 7);
            asm!("mov cr4, {}", in(reg) cr4);
            load_cr3(kernel_root);
            asm!("mov cr4, {}", in(reg) cr4 | 1 << 7);
        }
        let leaf1 = __cpuid(1);
        let mut rng = Rng::new(info.seed);
        let has_rdrand = leaf1.ecx & 1 << 30 != 0;
        for _ in 0..16 {
            rng.mix(rdtsc() ^ rdrand(has_rdrand));
        }
        let timer = if leaf1.ecx & 1 << 24 != 0 { TimerMode::Deadline } else { TimerMode::OneShot(lapic_rate(info.tsc_hz)) };
        // LVT timer: deadline mode is 0b10 in bits 17..19.
        lapic_write(0x320, VEC_TIMER as u32 | if timer == TimerMode::Deadline { 2 << 17 } else { 0 });
        let id = lapic_read(0x20);
        Machine {
            info,
            kernel_root,
            active: kernel_root,
            tsc0: rdtsc(),
            mult: ((1_000_000_000u128 << 32) / info.tsc_hz.max(1) as u128) as u64,
            timer,
            armed: u64::MAX,
            apic_id: if x2apic() { id } else { id >> 24 },
            rng,
            has_rdrand,
        }
    }

    pub fn features(&self) -> &'static str {
        match (x2apic(), self.timer == TimerMode::Deadline) {
            (true, true) => "x2APIC, TSC-deadline",
            (true, false) => "x2APIC, one-shot timer",
            (false, true) => "xAPIC, TSC-deadline",
            (false, false) => "xAPIC, one-shot timer",
        }
    }

    fn ioapic(&self, gsi: u32) -> Option<(u64, u32)> {
        let ios = &self.info.acpi.ioapics;
        (0..ios.len()).filter(|&i| ios[i].addr != 0).find_map(|i| {
            let va = IOAPIC_VA + i as u64 * PAGE + (ios[i].addr as u64 & (PAGE - 1));
            let n = (ioapic_rw(va, 1, None) >> 16 & 0xFF) + 1;
            (gsi >= ios[i].gsi_base && gsi < ios[i].gsi_base + n).then(|| (va, gsi - ios[i].gsi_base))
        })
    }
}

fn rdrand(available: bool) -> u64 {
    let mut v = 0;
    if available {
        // SAFETY: CPUID reported RDRAND. A failed read leaves zero, which the
        // generator mixes in harmlessly.
        unsafe { asm!("rdrand {}", out(reg) v, options(nomem, nostack)) }
    }
    v
}

fn pte_flags(p: Prot) -> u64 {
    let mut f = paging::U;
    if p.bits & prot::W != 0 {
        f |= paging::W;
    }
    if p.bits & prot::X == 0 {
        f |= paging::NX;
    }
    f | match p.cache {
        cache::WC => paging::PWT,
        cache::UC => paging::PWT | paging::PCD,
        _ => 0,
    }
}

impl Hal for Machine {
    type Space = Space;

    fn space_new(&mut self, frames: &mut Frames) -> Result<Space> {
        let root = Tables(Some(frames)).alloc().ok_or(Error::NoMemory)?;
        // SAFETY: both pages are valid tables; the upper half is shared.
        unsafe { core::ptr::copy_nonoverlapping(pm(self.kernel_root + 2048), pm(root + 2048), 2048) };
        Ok(Space { root })
    }

    fn space_free(&mut self, frames: &mut Frames, s: Space) {
        if self.active == s.root {
            // SAFETY: the kernel root maps everything the kernel uses.
            unsafe { load_cr3(self.kernel_root) };
            self.active = self.kernel_root;
        }
        fn free(frames: &mut Frames, table: u64, level: u32) {
            for i in 0..if level == 3 { 256 } else { 512 } {
                let e = Tables(None).read(table + i * 8);
                if level > 0 && e & paging::P != 0 {
                    free(frames, e & paging::ADDR, level - 1);
                }
            }
            frames.release(table);
        }
        free(frames, s.root, 3); // leaf frames belong to memory objects
    }

    fn space_activate(&mut self, s: &Space) {
        if self.active != s.root {
            // SAFETY: every space shares the kernel half.
            unsafe { load_cr3(s.root) };
            self.active = s.root;
        }
    }

    fn map(&mut self, frames: &mut Frames, s: &mut Space, va: u64, pa: u64, p: Prot) -> Result<()> {
        paging::map_4k(&mut Tables(Some(frames)), s.root, va, pa, pte_flags(p)).ok_or(Error::NoMemory)
    }

    fn unmap(&mut self, s: &mut Space, va: u64) {
        let mut m = Tables(None);
        let mut t = s.root;
        for level in [3, 2, 1] {
            let e = m.read(t + paging::index(va, level) * 8);
            if e & paging::P == 0 {
                return;
            }
            t = e & paging::ADDR;
        }
        m.write(t + paging::index(va, 0) * 8, 0);
        if self.active == s.root {
            // SAFETY: only drops a stale translation.
            unsafe { asm!("invlpg [{}]", in(reg) va, options(nostack)) };
        }
    }

    fn translate(&self, s: &Space, va: u64) -> Option<(u64, Prot)> {
        let m = Tables(None);
        let mut t = s.root;
        for level in [3, 2, 1, 0] {
            let e = m.read(t + paging::index(va, level) * 8);
            if e & (paging::P | paging::U) != paging::P | paging::U {
                return None;
            }
            if level == 0 {
                let bits = prot::R
                    | if e & paging::W != 0 { prot::W } else { 0 }
                    | if e & paging::NX == 0 { prot::X } else { 0 };
                return Some((e & paging::ADDR, Prot { bits, cache: 0 }));
            }
            t = e & paging::ADDR;
        }
        None
    }

    // SAFETY (all four): the core only passes ranges inside frames that belong
    // to the memory objects it is operating on, and no Rust reference to user
    // memory ever exists, so raw copies cannot alias a reference.
    fn phys_read(&self, pa: u64, b: &mut [u8]) {
        unsafe { core::ptr::copy_nonoverlapping(pm(pa), b.as_mut_ptr(), b.len()) }
    }
    fn phys_write(&mut self, pa: u64, b: &[u8]) {
        unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), pm(pa), b.len()) }
    }
    fn phys_copy(&mut self, dst: u64, src: u64, len: usize) {
        unsafe { core::ptr::copy(pm(src), pm(dst), len) }
    }
    fn phys_zero(&mut self, pa: u64, len: usize) {
        unsafe { core::ptr::write_bytes(pm(pa), 0, len) }
    }

    fn now(&self) -> u64 {
        ((rdtsc().wrapping_sub(self.tsc0)) as u128 * self.mult as u128 >> 32) as u64
    }
    fn unix_base_ns(&self) -> u64 {
        self.info.unix_secs * 1_000_000_000
    }

    fn set_timer(&mut self, deadline: u64) {
        if deadline == self.armed {
            return;
        }
        self.armed = deadline;
        let ticks = |ns: u64| ((ns as u128) << 32).div_ceil(self.mult.max(1) as u128);
        match self.timer {
            TimerMode::Deadline => {
                let at = if deadline == u64::MAX { 0 } else { (self.tsc0 as u128 + ticks(deadline)) as u64 };
                // SAFETY: IA32_TSC_DEADLINE, present per CPUID.
                unsafe { wrmsr(0x6E0, at) }
            }
            TimerMode::OneShot(rate) => {
                let n = if deadline == u64::MAX {
                    0
                } else {
                    let tsc = ticks(deadline.saturating_sub(self.now()));
                    // Too far away for 32 bits: wake early and re-arm.
                    ((tsc * rate as u128) >> 20).clamp(1, u32::MAX as u128) as u32
                };
                lapic_write(0x380, n);
            }
        }
    }

    fn irq_setup(&mut self, line: u32, flags: u64, vector: u8) -> Result<(u32, bool)> {
        let (mut gsi, mut low, mut level) = (line, flags & irqflag::ACTIVE_LOW != 0, flags & irqflag::LEVEL != 0);
        if flags & irqflag::ISA != 0
            && let Some(o) = self.info.acpi.overrides.iter().find(|o| o.flags >> 31 != 0 && o.isa == line)
        {
            (gsi, low, level) = (o.gsi, o.flags & 1 != 0, o.flags & 2 != 0);
        }
        let (va, n) = self.ioapic(gsi).ok_or(Error::NotFound)?;
        ioapic_rw(va, 0x10 + n * 2, Some(1 << 16));
        ioapic_rw(va, 0x11 + n * 2, Some(self.apic_id << 24));
        ioapic_rw(va, 0x10 + n * 2, Some(vector as u32 | (low as u32) << 13 | (level as u32) << 15 | 1 << 16));
        Ok((gsi, level))
    }

    fn irq_mask(&mut self, gsi: u32, masked: bool) {
        if let Some((va, n)) = self.ioapic(gsi) {
            let v = ioapic_rw(va, 0x10 + n * 2, None);
            ioapic_rw(va, 0x10 + n * 2, Some(if masked { v | 1 << 16 } else { v & !(1 << 16) }));
        }
    }

    fn msi_message(&self, vector: u8) -> (u32, u32) {
        (0xFEE0_0000 | self.apic_id << 12, vector as u32)
    }

    fn port_in(&mut self, p: u16, width: u8) -> u32 {
        port(p, width, None)
    }
    fn port_out(&mut self, p: u16, width: u8, val: u32) {
        port(p, width, Some(val));
    }

    fn log(&mut self, b: &[u8]) {
        console().write(b);
    }
    fn klog_read(&self, out: &mut Vec<u8>) {
        console().read_log(out);
    }
    fn random(&mut self, buf: &mut [u8]) {
        self.rng.mix(rdtsc() ^ rdrand(self.has_rdrand));
        self.rng.fill(buf);
    }

    fn power(&mut self, op: u64) {
        let a = &self.info.acpi;
        match op {
            power::CONSOLE_OFF => console().screen_off(),
            power::OFF => {
                if a.s5a != u32::MAX && a.pm1a_cnt != 0 {
                    let pm1 = a.pm1a_cnt as u16;
                    if port(pm1, 2, None) & 1 == 0 && a.smi_cmd != 0 && a.acpi_enable != 0 {
                        outb(a.smi_cmd as u16, a.acpi_enable as u8);
                        let t = self.now();
                        while port(pm1, 2, None) & 1 == 0 && self.now() - t < 1_000_000_000 {}
                    }
                    port(pm1, 2, Some(a.s5a << 10 | 1 << 13));
                    if a.pm1b_cnt != 0 {
                        port(a.pm1b_cnt as u16, 2, Some(a.s5b << 10 | 1 << 13));
                    }
                }
                console().write(b"[kernel] power off did not take effect; it is safe to switch off now\n");
            }
            power::REBOOT => {
                match a.reset_space {
                    1 => outb(a.reset_addr as u16, a.reset_value as u8),
                    // SAFETY: the firmware's own reset register, inside the
                    // physical map the loader built.
                    0 => unsafe { pm(a.reset_addr).write_volatile(a.reset_value as u8) },
                    _ => {}
                }
                let t = self.now();
                while self.now() - t < 50_000_000 {}
                outb(0xCF9, 0x06);
                outb(0x64, 0xFE);
            }
            _ => {}
        }
    }

    fn idle_frame(&self) -> Frame {
        unsafe extern "C" {
            fn idle_loop();
        }
        let sp = &raw const IDLE_STACK as u64 + size_of::<Stack>() as u64;
        Frame { rip: idle_loop as *const () as u64, cs: KERNEL_CS, ss: KERNEL_SS, rflags: 0x202, rsp: sp, ..Default::default() }
    }
}

// ---------------------------------------------------------------------------
// Interrupt controllers
// ---------------------------------------------------------------------------

fn x2apic() -> bool {
    // SAFETY: IA32_APIC_BASE exists on every CPU with a local APIC.
    unsafe { rdmsr(0x1B) & 1 << 10 != 0 }
}
fn lapic_write(reg: u32, v: u32) {
    // SAFETY: the window was mapped uncached by the loader; offsets used here
    // are architectural registers.
    unsafe {
        if x2apic() { wrmsr(0x800 + (reg >> 4), v as u64) } else { ((LAPIC_VA + reg as u64) as *mut u32).write_volatile(v) }
    }
}
fn lapic_read(reg: u32) -> u32 {
    // SAFETY: as above.
    unsafe {
        if x2apic() { rdmsr(0x800 + (reg >> 4)) as u32 } else { ((LAPIC_VA + reg as u64) as *const u32).read_volatile() }
    }
}
fn ioapic_rw(va: u64, reg: u32, val: Option<u32>) -> u32 {
    // SAFETY: select/window register pair of an I/O APIC mapped by the loader.
    unsafe {
        (va as *mut u32).write_volatile(reg);
        let win = (va + 0x10) as *mut u32;
        match val {
            Some(v) => {
                win.write_volatile(v);
                v
            }
            None => win.read_volatile(),
        }
    }
}

/// Measure the APIC timer against the TSC for 10 ms.
fn lapic_rate(tsc_hz: u64) -> u64 {
    lapic_write(0x320, 1 << 16 | VEC_TIMER as u32);
    lapic_write(0x380, u32::MAX);
    let t0 = rdtsc();
    while rdtsc() - t0 < tsc_hz / 100 {}
    let (dt, n) = (rdtsc() - t0, u32::MAX - lapic_read(0x390));
    lapic_write(0x380, 0);
    ((n as u128) << 20).div_ceil(dt as u128) as u64
}

fn init_apic() {
    // The legacy PICs must stay quiet; remap them first so that a stray
    // interrupt cannot masquerade as a CPU exception.
    for (p, v) in [(0x20, 0x11), (0xA0, 0x11), (0x21, 0xF0), (0xA1, 0xF8), (0x21, 4), (0xA1, 2), (0x21, 1), (0xA1, 1), (0x21, 0xFF), (0xA1, 0xFF)] {
        outb(p, v);
    }
    // SAFETY: enabling the local APIC is required before using it; x2APIC is
    // only selected when CPUID advertises it.
    unsafe {
        let base = rdmsr(0x1B);
        if base & 1 << 11 == 0 {
            wrmsr(0x1B, base | 1 << 11);
        }
        if __cpuid(1).ecx & 1 << 21 != 0 {
            wrmsr(0x1B, base | 1 << 11 | 1 << 10);
        }
    }
    for (r, v) in [(0x80, 0), (0x350, 1 << 16), (0x360, 0x400), (0x370, 0xFE), (0x3E0, 0xB), (0xF0, 0x100 | VEC_SPURIOUS as u32)] {
        lapic_write(r, v);
    }
    lapic_write(0xB0, 0); // acknowledge anything the firmware left pending
}

// ---------------------------------------------------------------------------
// Descriptor tables and entry code
// ---------------------------------------------------------------------------

#[repr(C, align(16))]
struct Stack([u8; 16384]);
static mut IDLE_STACK: Stack = Stack([0; 16384]);
static mut FAULT_STACK: Stack = Stack([0; 16384]);

#[repr(C, packed(4))]
struct Tss {
    _r0: u32,
    rsp: [u64; 3],
    _r1: u64,
    ist: [u64; 7],
    _r2: u64,
    _r3: u16,
    iomap: u16,
}
static mut TSS: Tss = Tss { _r0: 0, rsp: [0; 3], _r1: 0, ist: [0; 7], _r2: 0, _r3: 0, iomap: 104 };
static mut GDT: [u64; 7] = [
    0,
    0x00AF_9B00_0000_FFFF, // 08 kernel code
    0x00CF_9300_0000_FFFF, // 10 kernel data
    0x00CF_F300_0000_FFFF, // 18 user data
    0x00AF_FB00_0000_FFFF, // 20 user code
    0,
    0, // 28 TSS
];
static mut IDT: [[u64; 2]; 256] = [[0; 2]; 256];

/// Per-CPU block addressed through GS: kernel stack, scratch for user RSP.
#[repr(C)]
struct PerCpu {
    kstack: u64,
    user_rsp: u64,
}
static mut CPU0: PerCpu = PerCpu { kstack: KSTACK_TOP, user_rsp: 0 };

global_asm!(
    r#"
.section .text
.macro PUSH_REGS
    pushq %rax; pushq %rbx; pushq %rcx; pushq %rdx; pushq %rsi; pushq %rdi; pushq %rbp
    pushq %r8; pushq %r9; pushq %r10; pushq %r11; pushq %r12; pushq %r13; pushq %r14; pushq %r15
.endm

# Interrupts and exceptions: 256 stubs, 16 bytes apart.
.balign 16
.global isr_table
isr_table:
.set i, 0
.rept 256
    .balign 16
    .if (i == 8) || (i >= 10 && i <= 14) || (i == 17) || (i == 21) || (i == 29) || (i == 30)
    .else
        pushq $0
    .endif
    pushq $i
    jmp isr_common
    .set i, i + 1
.endr

.balign 16
isr_common:
    PUSH_REGS
    testb $3, 144(%rsp)          # saved CS: did we come from user mode?
    jz 1f
    swapgs
1:  cld
    movq %rsp, %rdi
    call rust_trap
trap_exit:
    testb $3, 144(%rsp)          # the frame may now belong to someone else
    jz 2f
    swapgs
2:  popq %r15; popq %r14; popq %r13; popq %r12; popq %r11; popq %r10; popq %r9; popq %r8
    popq %rbp; popq %rdi; popq %rsi; popq %rdx; popq %rcx; popq %rbx; popq %rax
    addq $16, %rsp
    iretq

.balign 16
.global syscall_entry
syscall_entry:
    swapgs
    movq %rsp, %gs:8
    movq %gs:0, %rsp
    pushq $0x1B                  # user SS
    pushq %gs:8
    pushq %r11
    pushq $0x23                  # user CS
    pushq %rcx
    pushq $0
    pushq $256
    PUSH_REGS
    movq %rsp, %rdi
    call rust_trap
    jmp trap_exit

.global idle_loop
idle_loop:
    sti
    hlt
    jmp idle_loop

.global _start
_start:
    andq $-16, %rsp
    call rust_start
    ud2

.global enter_first
enter_first:                     # (frame) -> never: load it like a trap exit
    movq %rdi, %rsp
    jmp trap_exit
"#,
    options(att_syntax)
);

unsafe fn init_cpu() {
    unsafe extern "C" {
        static isr_table: [[u8; 16]; 256];
        fn syscall_entry();
    }
    // SAFETY: runs once, before any of these tables are in use, on the only CPU.
    unsafe {
        let fault_top = &raw const FAULT_STACK as u64 + size_of::<Stack>() as u64;
        TSS.rsp[0] = KSTACK_TOP;
        TSS.ist[0] = fault_top;
        let t = &raw const TSS as u64;
        GDT[5] = 103 | (t & 0xFF_FFFF) << 16 | 0x89 << 40 | (t >> 24 & 0xFF) << 56;
        GDT[6] = t >> 32;
        let table = &raw const isr_table as u64;
        for v in 0..256u64 {
            let h = table + v * 16;
            let ist = matches!(v, 2 | 8 | 18) as u64;
            IDT[v as usize] = [h & 0xFFFF | KERNEL_CS << 16 | ist << 32 | 0x8E << 40 | (h >> 16 & 0xFFFF) << 48, h >> 32];
        }
        #[repr(C, packed)]
        struct Ptr(u16, u64);
        asm!("lgdt [{}]", in(reg) &Ptr(55, &raw const GDT as u64));
        asm!("lidt [{}]", in(reg) &Ptr(4095, &raw const IDT as u64));
        asm!(
            "push 0x08", "lea {t}, [rip + 2f]", "push {t}", "retfq", "2:",
            "mov ss, {d:x}", "xor {d:e}, {d:e}", "mov ds, {d:x}", "mov es, {d:x}", "mov fs, {d:x}", "mov gs, {d:x}",
            t = out(reg) _, d = inout(reg) 0x10u64 => _
        );
        asm!("ltr {:x}", in(reg) 0x28u16);

        wrmsr(0xC000_0101, &raw const CPU0 as u64); // GS base while in the kernel
        wrmsr(0xC000_0102, 0); // and what user mode sees
        wrmsr(0xC000_0080, rdmsr(0xC000_0080) | 1 | 1 << 11); // SYSCALL, NX
        wrmsr(0xC000_0081, KERNEL_CS << 32 | 0x10 << 48);
        wrmsr(0xC000_0082, syscall_entry as *const () as u64);
        wrmsr(0xC000_0084, 0x4_7700); // mask AC, NT, IOPL, DF, IF, TF
        wrmsr(0x277, 0x0007_0406_0007_0106); // PAT: WB, WC, UC-, UC, WB, WT, UC-, UC

        // Write protection on, caches on. No FPU/SSE anywhere yet: with EM set
        // and OSFXSR clear every such instruction faults, so no register state
        // can leak between processes.
        let mut cr0: u64;
        asm!("mov {}, cr0", out(reg) cr0);
        cr0 = cr0 & !(1 << 29 | 1 << 30 | 1 << 1) | 1 << 16 | 1 << 2;
        asm!("mov cr0, {}", in(reg) cr0);
        let mut cr4: u64;
        asm!("mov {}, cr4", out(reg) cr4);
        cr4 &= !(1 << 9 | 1 << 10 | 1 << 18 | 1 << 16 | 1 << 8);
        let f = if __cpuid(0).eax >= 7 { __cpuid_count(7, 0) } else { core::mem::zeroed() };
        cr4 |= (f.ebx as u64 >> 7 & 1) << 20 | (f.ebx as u64 >> 20 & 1) << 21 | (f.ecx as u64 >> 2 & 1) << 11;
        asm!("mov cr4, {}", in(reg) cr4);
    }
}

// ---------------------------------------------------------------------------
// Kernel entry and traps
// ---------------------------------------------------------------------------

struct Global<T>(UnsafeCell<T>);
// SAFETY: see the module invariants; there is exactly one thread of control.
unsafe impl<T> Sync for Global<T> {}
static STATE: Global<Option<Kernel<Machine>>> = Global(UnsafeCell::new(None));
static CONSOLE: Global<Console> = Global(UnsafeCell::new(Console::new()));
static FB: Global<Option<abi::FbInfo>> = Global(UnsafeCell::new(None));

#[allow(clippy::mut_from_ref)]
fn console() -> &'static mut Console {
    // SAFETY: never held across a call that could take it again.
    unsafe { &mut *CONSOLE.0.get() }
}
pub fn print(s: &str) {
    console().write(s.as_bytes());
}

#[unsafe(no_mangle)]
unsafe extern "C" fn rust_start(info: &'static BootInfo) -> ! {
    // SAFETY: called once by the loader, interrupts off, on the boot stack.
    unsafe {
        init_cpu();
        console().init(info.fb);
        *FB.0.get() = Some(info.fb);
        assert!(info.magic == BOOT_MAGIC, "loader and kernel versions do not match");
        let regions = &info.regions[..info.n_regions as usize];
        let total: u64 = regions.iter().filter(|r| r.kind == 1).map(|r| r.len).sum();
        let size = (total / 128).clamp(16 << 20, 256 << 20) & !(PAGE - 1);
        let big = regions.iter().filter(|r| r.kind == 1 && r.len >= size * 2).max_by_key(|r| r.base);
        let big = big.expect("not enough memory");
        let base = big.base + big.len - size;
        heap::init((PHYSMAP + base) as usize, size as usize);
        init_apic();
        let mut k = crate::boot(info, (base, size));
        let mut frame = Frame::default();
        k.trap(&mut frame, Event::Nothing);
        *STATE.0.get() = Some(k);
        unsafe extern "C" {
            fn enter_first(f: *const Frame) -> !;
        }
        enter_first(&frame)
    }
}

#[unsafe(no_mangle)]
extern "C" fn rust_trap(frame: &mut Frame) {
    let v = frame.vector;
    if v == 2 {
        return; // NMI: may interrupt anything, so touch nothing
    }
    if frame.cs & 3 == 0 && v < 32 {
        // SAFETY: CR2 is readable at ring 0.
        let cr2: u64;
        unsafe { asm!("mov {}, cr2", out(reg) cr2) };
        panic!("CPU exception {v} in the kernel, error {:#x}, address {cr2:#x}\n{frame:#x?}", frame.error);
    }
    // SAFETY: traps do not nest (interrupts are off in the kernel and kernel
    // exceptions diverge above), so this is the only live reference.
    let Some(k) = (unsafe { &mut *STATE.0.get() }) else { return };
    let ev = match v {
        VEC_SYSCALL => Event::Syscall,
        VEC_SPURIOUS => return,
        32..=254 => {
            lapic_write(0xB0, 0);
            if v == VEC_TIMER {
                k.hal.armed = u64::MAX - 1; // it fired: force re-arming
                Event::Timer
            } else {
                Event::Irq(v as u8)
            }
        }
        _ => Event::Fault(FaultInfo {
            what: match v {
                0 => "divide error",
                3 => "breakpoint",
                6 => "invalid instruction",
                7 => "FPU use",
                13 => "general protection fault",
                14 if frame.error & 16 != 0 => "page fault (execute)",
                14 if frame.error & 2 != 0 => "page fault (write)",
                14 => "page fault (read)",
                _ => "CPU exception",
            },
            addr: if v == 14 {
                let a: u64;
                // SAFETY: CR2 is readable at ring 0.
                unsafe { asm!("mov {}, cr2", out(reg) a) };
                a
            } else {
                frame.rip
            },
        }),
    };
    k.trap(frame, ev);
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    struct W;
    impl core::fmt::Write for W {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            print(s);
            Ok(())
        }
    }
    // SAFETY: the machine is about to halt; nothing else runs.
    if let Some(fb) = unsafe { *FB.0.get() } {
        console().panic_screen(fb);
    }
    let _ = core::fmt::Write::write_fmt(&mut W, format_args!("\nKERNEL PANIC: {info}\n"));
    loop {
        // SAFETY: stop for good with interrupts off.
        unsafe { asm!("cli", "hlt") }
    }
}
