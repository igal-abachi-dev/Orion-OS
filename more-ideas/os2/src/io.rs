//! The native drivers are single-threaded and never run concurrently with
//! firmware device drivers. These primitives are private to the PC HAL.
use core::arch::asm;

pub fn input(port: u16) -> u8 {
    let byte;
    // SAFETY: ring 0 on x86_64; callers use the fixed PC device port map.
    unsafe { asm!("in al, dx",in("dx") port,out("al") byte,options(nostack,preserves_flags)) }
    byte
}
pub fn output(port: u16, byte: u8) {
    // SAFETY: same fixed hardware profile as input().
    unsafe { asm!("out dx, al",in("dx") port,in("al") byte,options(nostack,preserves_flags)) }
}
pub fn read_word(port: u16) -> u16 {
    let word;
    // SAFETY: only used on the ATA data register after DRQ.
    unsafe { asm!("in ax, dx",in("dx") port,out("ax") word,options(nostack,preserves_flags)) }
    word
}
pub fn write_word(port: u16, word: u16) {
    // SAFETY: only used on the ATA data register after DRQ.
    unsafe { asm!("out dx, ax",in("dx") port,in("ax") word,options(nostack,preserves_flags)) }
}
pub fn tcg() -> bool {
    use core::arch::x86_64::__cpuid;
    if __cpuid(1).ecx & (1 << 31) == 0 {
        return false;
    }
    let v = __cpuid(0x40000000);
    [v.ebx, v.ecx, v.edx]
        == [
            u32::from_le_bytes(*b"TCGT"),
            u32::from_le_bytes(*b"CGTC"),
            u32::from_le_bytes(*b"GTCG"),
        ]
}
pub fn trace(s: &str) {
    if tcg() {
        for b in s.bytes().chain([10]) {
            output(0xe9, b)
        }
    }
}
pub fn halt() -> ! {
    loop {
        // SAFETY: unrecoverable kernel failure, no further execution needed.
        unsafe { asm!("cli", "hlt", options(nostack, nomem)) }
    }
}
pub fn key() -> Option<u8> {
    let flags = input(0x64);
    if flags & 1 == 0 {
        return None;
    }
    let value = input(0x60);
    (flags & 0xe0 == 0).then_some(value)
}
