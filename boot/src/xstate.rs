//! Architectural standard-format XSAVE geometry. Feature bits, never model
//! names, select the supported subset on the executing CPU.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Layout {
    avx: bool,
}
impl Layout {
    pub fn detect(cpuid: impl Fn(u32, u32) -> [u32; 4]) -> Option<Self> {
        if cpuid(0, 0)[0] < 13 {
            return None;
        }
        let [_, _, ecx, edx] = cpuid(1, 0);
        const REQUIRED: u32 = (1 << 26) | (1 << 25) | (1 << 24) | 1;
        if edx & REQUIRED != REQUIRED || ecx & (1 << 26) == 0 {
            return None;
        }
        let [mask, _, max, _] = cpuid(13, 0);
        if mask & 3 != 3 || max < 576 {
            return None;
        }
        let avx = ecx & (1 << 28) != 0 && mask & 4 != 0;
        if avx {
            let [bytes, offset, flags, _] = cpuid(13, 2);
            if bytes != 256 || offset != 576 || flags & 1 != 0 || max < 832 {
                return None;
            }
        }
        Some(Self { avx })
    }
    pub const fn mask(self) -> u32 {
        if self.avx { 7 } else { 3 }
    }
    pub const fn bytes(self) -> usize {
        if self.avx { 832 } else { 576 }
    }
    /// Check the destination profile and live controls before XRSTOR.
    /// Read XCR0 only after confirming that OSXSAVE is active.
    pub fn can_restore(self, local: Option<Self>, cr4: u64, xcr0: impl FnOnce() -> u64) -> bool {
        const REQUIRED: u64 = (1 << 18) | (1 << 10) | (1 << 9);
        local == Some(self) && cr4 & REQUIRED == REQUIRED && xcr0() == u64::from(self.mask())
    }
    pub fn compatible(self, local: Self, xcr0: u64, active: u32) -> bool {
        self == local && xcr0 == u64::from(self.mask()) && active as usize == self.bytes()
    }
}
