//! Checked integer frame shared with the x86 entry assembler.
#![forbid(unsafe_code)]
const CS: u64 = 0x33;
const SS: u64 = 0x2b;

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
    pub(crate) fn args(&self) -> [u64; 6] {
        [self.rdi, self.rsi, self.rdx, self.r10, self.r8, self.r9]
    }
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
    /// Apply only to a hardware capture. RF can be synthesized on interrupt.
    /// There is no single-step contract yet. Drop TF, NT, RF, AC and ID while
    /// preserving arithmetic flags, DF and IF. Privileged bits remain invalid.
    pub(crate) fn normalize_captured(&mut self) {
        self.flags &= !((1 << 8) | (1 << 14) | (1 << 16) | (1 << 18) | (1 << 21));
    }
    pub(crate) fn valid(&self) -> bool {
        self.cs == CS
            && self.ss == SS
            && (4096..1 << 47).contains(&self.pc)
            && (4096..1 << 47).contains(&self.sp)
            && self.flags & 2 != 0
            && self.flags & !0xed7 == 0
    }
}
