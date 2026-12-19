#![no_std]
#![no_main]

use quartz_boot as boot;
mod handoff;
mod mmu;
mod serial;
mod timer;
mod traps;

// SAFETY: This linker-defined symbol points at the dedicated R identity field.
unsafe extern "C" {
    static RUN: [u8; 64];
}

// SAFETY: Linker orders these disjoint, aligned sections in the writable
// segment. Limine owns mutable records until it enters the BSP exactly once.
#[used]
#[unsafe(link_section = ".limine_requests_start")]
static START: [u64; 4] = boot::START;
// SAFETY: Only Limine writes this unique tag before entry.
#[used]
#[unsafe(link_section = ".limine_base")]
static mut BASE: [u64; 3] = boot::BASE;
// SAFETY: Exclusive loader writes precede any kernel access to responses.
#[used]
#[unsafe(link_section = ".limine_requests")]
static mut REQUESTS: boot::Requests = boot::REQUESTS;
// SAFETY: Read-only delimiter in a dedicated linker section.
#[used]
#[unsafe(link_section = ".limine_requests_end")]
static END: [u64; 2] = boot::END;
// SAFETY: Immutable identity lives in the R segment, with no writable data.
#[used]
#[unsafe(link_section = ".rodata.identity")]
static ID: [u8; 8] = *b"Quartz\0\0";

// SAFETY: BSP alone enters this RX label at CPL0. Switch to the private
// mapped RW stack before any push, enforce SysV alignment, never return.
core::arch::global_asm!(r#"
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
    call {rust}
2:  cli
    hlt
    jmp 2b
"#,rust=sym entry);

extern "C" fn entry() -> ! {
    serial::initialize();
    serial::line(format_args!("[QZ:ENTRY]"));
    // SAFETY: Sole invocation on the BSP before interrupts and loader reclamation.
    let state = unsafe { handoff::take() }.unwrap_or_else(|e| {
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
    if handoff::stage() != 0 {
        // SAFETY: All APs parked, BSP IF clear after timer proof, descriptor
        // tables resident and boot metadata copied to the linked image.
        let result = unsafe { mmu::activate(state) }.and_then(|tables| {
            if handoff::stage() >= 2 {
                mmu::prove(tables, state)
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
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    serial::line(format_args!("[QZ:PANIC]"));
    halt()
}
