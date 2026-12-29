//! Q35 single-CPU calibration against PIT channel 2, then local one-shots.
use super::{handoff::State, serial};
use core::{
    arch::asm,
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};
type Result<T> = core::result::Result<T, &'static str>;
static TICKS: AtomicU32 = AtomicU32::new(0);
static DELAY: AtomicU32 = AtomicU32::new(0);

// Monotonic interrupt count. Before IPC-A2 the calibration ends at tick 3.
pub(crate) fn trace_tick() -> u64 {
    u64::from(TICKS.load(Ordering::Relaxed))
}

#[repr(u32)]
enum Input {
    Base = 0x1b,
    Id = 0x802,
    Version = 0x803,
    Current = 0x839,
    #[cfg(feature = "lab")]
    Pending32 = 0x821,
}
#[repr(u32)]
enum Output {
    Base = 0x1b,
    Initial = 0x838,
    Eoi = 0x80b,
    Timer = 0x832,
    Spurious = 0x80f,
    Priority = 0x808,
    Divide = 0x83e,
    Lint0 = 0x835,
    Lint1 = 0x836,
    Error = 0x837,
    Performance = 0x834,
    Thermal = 0x833,
    Corrected = 0x82f,
}
#[repr(u16)]
enum Port {
    Gate = 0x61,
    Control = 0x43,
    Data = 0x42,
    Master = 0x21,
    Slave = 0xa1,
}
fn read(reg: Input) -> u64 {
    let (a, d): (u32, u32);
    // SAFETY: CPL0, only IA32_APIC_BASE after CPUID and documented x2APIC
    // registers after mode activation are used by this module.
    unsafe {
        asm!("rdmsr",in("ecx")reg as u32,out("eax")a,out("edx")d,options(nostack));
    }
    (u64::from(d) << 32) | u64::from(a)
}
fn write(reg: Output, v: u64) {
    // SAFETY: Private BSP-only controller access. The enable write preserves
    // reserved IA32_APIC_BASE bits. All local APIC writes use supported MSRs.
    unsafe {
        asm!("wrmsr",in("ecx")reg as u32,in("eax")v as u32,in("edx")(v>>32)as u32,options(nostack));
    }
}
fn port(p: Port, v: u8) {
    // SAFETY: Only Q35 PIC masks and PIT2 control/data owned by BSP.
    unsafe {
        asm!("out dx,al",in("dx")p as u16,in("al")v,options(nostack));
    }
}
fn status() -> u8 {
    let v: u8;
    // SAFETY: Q35 PIT2 gate/status port, no other owner during calibration.
    unsafe {
        asm!("in al,0x61",out("al")v,options(nostack));
    }
    v
}
fn sample() -> Result<u32> {
    let saved = status();
    let low = saved & !3;
    port(Port::Gate, low);
    port(Port::Control, 0xb0);
    // PIT at 1193182 Hz, approximately 10ms.
    port(Port::Data, 11932u16 as u8);
    port(Port::Data, (11932u16 >> 8) as u8);
    write(Output::Initial, u32::MAX.into());
    let start = cycles();
    port(Port::Gate, low | 1);
    let mut seen_low = false;
    let mut ticks = 0;
    for _ in 0..1_000_000 {
        if status() & 32 == 0 {
            seen_low = true;
        } else if seen_low {
            ticks = u32::MAX - read(Input::Current) as u32;
            break;
        }
    }
    let elapsed = cycles()
        .checked_sub(start)
        .filter(|&n| n >= 100)
        .ok_or("TSC calibration")?;
    ORIGIN.store(start, Ordering::Relaxed);
    SCALE.store(elapsed, Ordering::Relaxed);
    port(Port::Gate, saved);
    write(Output::Initial, 0);
    if super::handoff::fault() == 3 {
        ticks = 0;
    }
    if !(100..u32::MAX).contains(&ticks) {
        return Err("calibration");
    }
    Ok(ticks)
}
pub fn interrupt(start: u64) {
    if TICKS.load(Ordering::Relaxed) >= 3 {
        #[cfg(feature = "lab")]
        IDLE_IRQS.fetch_add(1, Ordering::Relaxed);
        disarm(Some(start));
        return;
    }
    let n = TICKS.fetch_add(1, Ordering::Relaxed) + 1;
    write(Output::Eoi, 0);
    if n < 3 {
        write(Output::Initial, DELAY.load(Ordering::Relaxed).into());
    } else {
        write(Output::Timer, 0x10030);
    }
    serial::line(format_args!("[QZ:TICK] {n}"));
}
/// # Safety
/// Once on the masked BSP with vector 48 and spurious gates installed.
/// The firmware supplies immutable ACPI SDTs until boot memory reclaim.
pub unsafe fn prove(state: &State) -> Result<()> {
    let f = core::arch::x86_64::__cpuid(1);
    if f.edx & 0x230 != 0x230 || f.ecx & (1 << 21) == 0 {
        return Err("no x2apic");
    }
    let base = read(Input::Base);
    if base & 0x900 != 0x900 {
        return Err("apic disabled");
    }
    write(Output::Base, base | 0x400);
    if state.info.platform.bytes != 36 {
        return Err("missing rsdp");
    }
    // SAFETY: prove owns the immutable firmware tables through calibration.
    // The handoff reader bounds each RSDP and SDT access to firmware storage.
    let table = |p, n| unsafe { state.acpi(p, n) };
    quartz_boot::acpi::require_bsp(
        table(state.info.platform.base.0, 36)?,
        read(Input::Id) as u32,
        table,
    )?;
    port(Port::Master, 255);
    port(Port::Slave, 255);
    write(Output::Spurious, 0x1ff);
    write(Output::Priority, 0);
    let max = (read(Input::Version) >> 16) & 255;
    for (i, reg) in [
        Output::Timer,
        Output::Lint0,
        Output::Lint1,
        Output::Error,
        Output::Performance,
        Output::Thermal,
        Output::Corrected,
    ]
    .into_iter()
    .enumerate()
    {
        if i as u64 <= max {
            write(reg, 1 << 16);
        }
    }
    write(Output::Divide, 3);
    let delay = sample()?;
    DELAY.store(delay, Ordering::Relaxed);
    write(Output::Timer, 48);
    write(Output::Initial, delay.into());
    while TICKS.load(Ordering::Relaxed) < 3 {
        // SAFETY: Only the calibrated BSP timer is unmasked. STI shadow
        // covers HLT, CLI closes the window before the next counter check.
        unsafe {
            asm!("sti", "hlt", "cli", options(nostack));
        }
    }
    Ok(())
}

static ORIGIN: AtomicU64 = AtomicU64::new(0);
static SCALE: AtomicU64 = AtomicU64::new(1);
static IRQ_LATE: AtomicU32 = AtomicU32::new(0);
fn cycles() -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: TSC support is checked in prove. CPL0 reads only on the
    // boot CPU, ordered against the preceding and following interval.
    unsafe {
        asm!("lfence","rdtsc","lfence",out("eax")lo,out("edx")hi,options(nostack));
    }
    (u64::from(hi) << 32) | u64::from(lo)
}
pub(crate) fn now() -> u64 {
    nanos(cycles())
}
fn nanos(sample: u64) -> u64 {
    let since = sample.saturating_sub(ORIGIN.load(Ordering::Relaxed));
    let ns = u128::from(since) * 10_000_000 / u128::from(SCALE.load(Ordering::Relaxed));
    ns.min(u128::from(u64::MAX)) as u64
}
pub(crate) fn arm(ns: u64) {
    let ticks = (u128::from(DELAY.load(Ordering::Relaxed)) * u128::from(ns)).div_ceil(10_000_000);
    write(Output::Timer, 48);
    write(Output::Initial, ticks.clamp(1, u128::from(u32::MAX)) as u64);
}
pub(crate) fn disarm(stamp: Option<u64>) {
    write(Output::Timer, 0x10030);
    write(Output::Initial, 0);
    if let Some(start) = stamp {
        write(Output::Eoi, 0);
        watchdog(nanos(start), now());
    }
}
fn watchdog(start: u64, end: u64) {
    if quartz_core::sched::irq_overrun(start, end) {
        let _ = IRQ_LATE.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            Some(n.saturating_add(1))
        });
    }
}
#[cfg(feature = "lab")]
pub(crate) fn check_watchdog() -> bool {
    let before = IRQ_LATE.load(Ordering::Relaxed);
    watchdog(0, 200_000);
    IRQ_LATE.load(Ordering::Relaxed) == before.saturating_add(1)
}
#[cfg(feature = "lab")]
pub(crate) fn idle_until(at: u64) {
    idle(Some(at))
}
pub(crate) fn idle(until: Option<u64>) {
    if let Some(at) = until {
        let Some(ns) = quartz_core::sched::remaining(at, now()) else {
            return;
        };
        arm(ns);
    } else {
        disarm(None);
    }
    halt_masked();
}
fn halt_masked() {
    // SAFETY: Only the BSP timer and spurious vector are enabled. The
    // IDT is installed. Return masked even on a spurious wakeup.
    unsafe {
        asm!("sti", "hlt", "cli", options(nostack));
    }
    disarm(None);
}

#[cfg(feature = "lab")]
static IDLE_IRQS: AtomicU32 = AtomicU32::new(0);
/// Leave vector 48 pending with IF masked. Exercise the STI shadow at
/// HLT, then queue another expiry before the first user slice is armed.
#[cfg(feature = "lab")]
pub(crate) fn queue_pending() -> bool {
    arm(1);
    // Current count can reach zero before vector 48 reaches IRR.
    // Re-arming in that gap can cancel the very request being tested.
    let until = now().saturating_add(50_000_000);
    while read(Input::Pending32) & (1 << 16) == 0 {
        if now() >= until {
            return false;
        }
        core::hint::spin_loop();
    }
    true
}
#[cfg(feature = "lab")]
pub(crate) fn probe_pending() -> bool {
    let before = IDLE_IRQS.load(Ordering::Relaxed);
    if !queue_pending() {
        return false;
    }
    halt_masked();
    IDLE_IRQS.load(Ordering::Relaxed) != before && queue_pending()
}
