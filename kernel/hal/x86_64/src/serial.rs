//! Early Q35 BSP console. No locks, allocations or unbounded UART waits.
use core::{arch::asm, fmt::Write};
const COM1: u16 = 0x3f8;
fn send(reg: u16, value: u8) {
    // SAFETY: Private offsets below are COM1 registers owned by the CPL0
    // bootstrap CPU with interrupts masked, before driver assignment.
    unsafe {
        asm!("out dx, al",in("dx") COM1+reg,in("al")value,options(nostack,nomem,preserves_flags));
    }
}

pub fn initialize() {
    for (r, b) in [(1, 0), (3, 128), (0, 1), (1, 0), (3, 3), (2, 199), (4, 11)] {
        send(r, b);
    }
}
struct Port;
impl Write for Port {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for byte in s.bytes() {
            let mut budget = 65536;
            loop {
                let status: u8;
                // SAFETY: LSR is the read-only status port of the BSP-owned COM1.
                unsafe {
                    asm!("in al, dx",in("dx") COM1+5,out("al")status,options(nostack,nomem,preserves_flags));
                }
                if status & 32 != 0 {
                    break;
                }
                budget -= 1;
                if budget == 0 {
                    return Err(core::fmt::Error);
                }
            }
            send(0, byte);
        }
        Ok(())
    }
}

fn identity() -> [u8; 64] {
    // SAFETY: The linker supplies an immutable, fully initialized 64-byte
    // field in the kernel R segment. Host stamping finishes before launch.
    unsafe { core::ptr::read_volatile(&raw const super::RUN) }
}

#[cfg(feature = "lab")]
pub(crate) fn build_id() -> Option<u64> {
    let tag = identity();
    u64::from_str_radix(core::str::from_utf8(&tag[40..56]).ok()?, 16).ok()
}

pub fn line(args: core::fmt::Arguments<'_>) {
    let tag = identity();
    let n = tag.iter().position(|b| *b == 0).unwrap_or(tag.len());
    let id = core::str::from_utf8(&tag[..n]).unwrap_or("invalid");
    let build = core::str::from_utf8(&tag[40..56])
        .unwrap_or("invalid")
        .trim_end_matches('\0');
    let _ = writeln!(Port, "{args} build={build} run={id}\r");
}
