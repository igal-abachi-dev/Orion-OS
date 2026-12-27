//! Q35 BSP adapter. Only the loader handoff is public.
#![no_std]
#![cfg(all(target_arch = "x86_64", target_os = "none"))]
use quartz_boot as boot;
mod execution;
mod handoff;
mod heap;
mod mmu;
mod serial;
mod timer;
mod traps;

// SAFETY: This linker-defined symbol points at the dedicated R identity field.
unsafe extern "C" {
    static RUN: [u8; 64];
    static MODULE_DIGEST: [u8; 32];
}

// SAFETY: BSP alone enters this RX label at CPL0. Switch to the private
// mapped RW stack before any push, enforce SysV alignment, never return.
core::arch::global_asm!(
    r#"
.section .text.entry,"ax"
.global _start
.balign 16
_start:
    cli
    cld
    lea rsp, [rip + __stack_top]
    test rsp, 15
    jnz 2f
    xor ebp, ebp
    call qz_bootstrap
2:  cli
    hlt
    jmp 2b
"#
);

/// # Safety
/// Called once by the trusted Q35 loader integration at CPL0 with IF clear,
/// APs parked and the private stack active. Both aligned pointers refer to
/// initialized loader records in the linked image. All response memory and
/// ACPI data must meet the boot protocol, remain mapped and be quiescent.
pub unsafe fn start(base: *const [u64; 3], requests: *const boot::Requests) -> ! {
    serial::initialize();
    serial::line(format_args!("[QZ:ENTRY]"));
    #[cfg(feature = "lab")]
    if handoff::fault() == 17 {
        panic!("injected failure");
    }
    // SAFETY: Sole invocation on the BSP before interrupts and loader reclamation.
    let state = unsafe { handoff::take(base, requests) }.unwrap_or_else(|e| {
        serial::line(format_args!("[QZ:HALT] {e}"));
        halt();
    });
    // SAFETY: Single BSP in early CPL0 entry with interrupts still masked.
    unsafe {
        traps::install();
    }
    // SAFETY: Q35 BSP after IDT installation with trusted ACPI firmware tables.
    if let Err(e) = unsafe { timer::prove(state) } {
        serial::line(format_args!("[QZ:HALT] {e}"));
        halt()
    }
    let fb = state.platform.display.filter(|_| handoff::fault() != 4);
    let drawn = fb.is_some_and(|f| {
        let Ok(start) = f.memory.direct(state.info.direct_map) else {
            return false;
        };
        boot::display::render(Some(f), |offset, value| {
            if (offset as u64) < f.memory.bytes {
                // SAFETY: Checked HHDM type-7 range reserved at handoff. The BSP
                // owns the console and writes bytes without device references.
                unsafe {
                    core::ptr::write_volatile((start.0 + offset as u64) as *mut u8, value);
                }
            }
        })
    });
    serial::line(format_args!(
        "[QZ:DISPLAY] {}",
        if drawn { "ready" } else { "serial" }
    ));
    serial::line(format_args!("[QZ:BOOT]"));
    if !cfg!(feature = "lab") || handoff::stage() != 0 {
        // SAFETY: All APs parked, BSP IF clear after timer proof, descriptor
        // tables resident and boot metadata copied to the linked image.
        let result = unsafe { mmu::activate(state) }.and_then(|tables| {
            if !cfg!(feature = "lab") || handoff::stage() >= 2 {
                mmu::start_user(tables, state)
            } else {
                Ok(())
            }
        });
        if let Err(e) = result {
            serial::line(format_args!("[QZ:HALT] {e}"));
        }
    }
    halt()
}

fn halt() -> ! {
    loop {
        // SAFETY: Kernel CPL0 with no further work, no stack or memory touched.
        unsafe {
            core::arch::asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    #[cfg(feature = "lab")]
    {
        let (file, line) = _info.location().map_or(("unknown", 0), |loc| {
            let name = loc
                .file()
                .rsplit(['/', '\\'])
                .next()
                .filter(|s| {
                    s.len() <= 64
                        && s.ends_with(".rs")
                        && s.bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                })
                .unwrap_or("unknown");
            (name, loc.line())
        });
        // Never format panic arguments. They may include addresses or user bytes.
        let reason = match _info.message().as_str() {
            Some("injected failure") => "injected",
            Some(s) if s.starts_with("assertion") => "assertion",
            Some(s) if s.contains("overflow") => "overflow",
            Some(s) if s.contains("bounds") => "bounds",
            Some(s) if s.contains("unreachable") => "unreachable",
            _ => "invariant",
        };
        serial::line(format_args!(
            "[QZ:PANIC] file={file} line={line} reason={reason}"
        ));
    }
    #[cfg(not(feature = "lab"))]
    serial::line(format_args!("[QZ:PANIC]"));
    halt()
}
