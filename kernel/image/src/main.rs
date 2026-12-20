#![no_std]
#![no_main]

use quartz_boot as boot;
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

// SAFETY: Only the x86 HAL entry trampoline calls this symbol. It runs
// once on the loader's BSP with a private stack and interrupts masked.
#[unsafe(no_mangle)]
unsafe extern "C" fn qz_bootstrap() -> ! {
    // SAFETY: These are the unique initialized Limine records declared
    // above. Loader writes have ended and its mappings are still live.
    unsafe { quartz_x86::start(&raw const BASE, &raw const REQUESTS) }
}
