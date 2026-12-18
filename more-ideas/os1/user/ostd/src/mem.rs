use crate::sys::call;
use crate::{Handle, Proc};
use abi::{PAGE, Result, memflag, nr, prot};

/// A capability to a range of memory that can be mapped or shared.
pub struct Mem(pub Handle);

impl Mem {
    pub fn new(len: u64) -> Result<Mem> {
        call(nr::MEM_CREATE, [len, 0, 0, 0, 0, 0]).map(|h| Mem(Handle::from_raw(h as u32)))
    }
    /// Physically contiguous memory for device DMA.
    pub fn contiguous(len: u64) -> Result<Mem> {
        call(nr::MEM_CREATE, [len, memflag::CONTIG, 0, 0, 0, 0]).map(|h| Mem(Handle::from_raw(h as u32)))
    }
    pub fn size(&self) -> u64 {
        call(nr::MEM_SIZE, [self.0.raw() as u64, 0, 0, 0, 0, 0]).unwrap_or(0)
    }
    fn map_raw(&self, proc: u32, va: u64, bits: u64) -> Result<u64> {
        call(nr::MEM_MAP, [proc as u64, self.0.raw() as u64, va, 0, 0, bits])
    }
    pub fn map(&self) -> Result<Mapping> {
        Ok(Mapping { va: self.map_raw(0, 0, prot::R | prot::W)?, len: self.size() as usize, rw: true })
    }
    pub fn map_ro(&self) -> Result<Mapping> {
        Ok(Mapping { va: self.map_raw(0, 0, prot::R)?, len: self.size() as usize, rw: false })
    }
    /// Map into a child under construction.
    pub fn map_into(&self, p: &Proc, va: u64, bits: u64) -> Result<()> {
        debug_assert!(va.is_multiple_of(PAGE));
        self.map_raw(p.0.raw(), va, bits).map(drop)
    }
}

/// Mapped shared or device memory. Because the other side may change it at any
/// time, it is never exposed as a Rust reference; all access is by value
/// through bounds-checked volatile or bulk copies.
pub struct Mapping {
    va: u64,
    len: usize,
    rw: bool,
}

impl Drop for Mapping {
    fn drop(&mut self) {
        let _ = call(nr::MEM_UNMAP, [self.va, 0, 0, 0, 0, 0]);
    }
}

macro_rules! scalar {
    ($($r:ident $w:ident $t:ty),*) => {$(
        pub fn $r(&self, off: usize) -> $t {
            let p = self.at(off, size_of::<$t>(), align_of::<$t>(), false) as *const $t;
            // SAFETY: `at` checked bounds and alignment; the mapping is live.
            unsafe { p.read_volatile() }
        }
        pub fn $w(&self, off: usize, v: $t) {
            let p = self.at(off, size_of::<$t>(), align_of::<$t>(), true) as *mut $t;
            // SAFETY: as above, and the mapping is writable.
            unsafe { p.write_volatile(v) }
        }
    )*};
}

impl Mapping {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    #[track_caller]
    fn at(&self, off: usize, n: usize, align: usize, write: bool) -> *mut u8 {
        assert!(off.checked_add(n).is_some_and(|e| e <= self.len), "mapping access out of bounds");
        assert!(off.is_multiple_of(align) && (self.rw || !write), "misaligned or read-only access");
        (self.va as usize + off) as *mut u8
    }
    scalar!(r8 w8 u8, r16 w16 u16, r32 w32 u32, r64 w64 u64);

    pub fn read(&self, off: usize, out: &mut [u8]) {
        let p = self.at(off, out.len(), 1, false);
        // SAFETY: bounds checked; `out` is private so the ranges are disjoint.
        unsafe { core::ptr::copy_nonoverlapping(p, out.as_mut_ptr(), out.len()) }
    }
    pub fn write(&self, off: usize, data: &[u8]) {
        let p = self.at(off, data.len(), 1, true);
        // SAFETY: as above.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len()) }
    }
    /// Copy pixels (or any words); `off` is in bytes.
    pub fn read_u32s(&self, off: usize, out: &mut [u32]) {
        let p = self.at(off, out.len() * 4, 4, false) as *const u32;
        // SAFETY: as above, with 4-byte alignment checked.
        unsafe { core::ptr::copy_nonoverlapping(p, out.as_mut_ptr(), out.len()) }
    }
    pub fn write_u32s(&self, off: usize, data: &[u32]) {
        let p = self.at(off, data.len() * 4, 4, true) as *mut u32;
        // SAFETY: as above.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len()) }
    }
    pub fn zero(&self, off: usize, n: usize) {
        // SAFETY: bounds checked.
        unsafe { core::ptr::write_bytes(self.at(off, n, 1, true), 0, n) }
    }
    /// Borrow immutable memory directly. For read-only objects whose content
    /// is fixed for the life of the system, such as the boot archive.
    pub fn leak_immutable(self) -> &'static [u8] {
        assert!(!self.rw);
        let (va, len) = (self.va, self.len);
        core::mem::forget(self);
        // SAFETY: the mapping is now permanent; callers use this only for the
        // boot archive, which nobody holds a writable capability to.
        unsafe { core::slice::from_raw_parts(va as *const u8, len) }
    }
}
