//! Global allocator: dlmalloc on top of anonymous memory objects.
use crate::sync::Lock;
use crate::sys::call;
use abi::{nr, prot};
use core::alloc::{GlobalAlloc, Layout};
use dlmalloc::{Allocator, Dlmalloc};

struct Os;
// SAFETY: every successful `alloc` returns a fresh, private, zeroed mapping.
unsafe impl Allocator for Os {
    fn alloc(&self, size: usize) -> (*mut u8, usize, u32) {
        let size = size.next_multiple_of(256 * 1024);
        let fail = (core::ptr::null_mut(), 0, 0);
        let Ok(h) = call(nr::MEM_CREATE, [size as u64, 0, 0, 0, 0, 0]) else { return fail };
        let va = call(nr::MEM_MAP, [0, h, 0, 0, 0, prot::R | prot::W]);
        let _ = call(nr::CLOSE, [h, 0, 0, 0, 0, 0]); // the mapping keeps it alive
        va.map_or(fail, |va| (va as *mut u8, size, 0))
    }
    fn remap(&self, _: *mut u8, _: usize, _: usize, _: bool) -> *mut u8 {
        core::ptr::null_mut()
    }
    fn free_part(&self, _: *mut u8, _: usize, _: usize) -> bool {
        false
    }
    fn free(&self, p: *mut u8, _: usize) -> bool {
        call(nr::MEM_UNMAP, [p as u64, 0, 0, 0, 0, 0]).is_ok()
    }
    fn can_release_part(&self, _: u32) -> bool {
        false
    }
    fn allocates_zeros(&self) -> bool {
        true
    }
    fn page_size(&self) -> usize {
        4096
    }
}

struct Heap(Lock<Dlmalloc<Os>>);
#[global_allocator]
static HEAP: Heap = Heap(Lock::new(Dlmalloc::new_with_allocator(Os)));

// SAFETY: dlmalloc upholds the contract; the lock serialises access.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        self.0.with(|h| unsafe { h.malloc(l.size(), l.align()) })
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        self.0.with(|h| unsafe { h.calloc(l.size(), l.align()) })
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        self.0.with(|h| unsafe { h.free(p, l.size(), l.align()) })
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        self.0.with(|h| unsafe { h.realloc(p, l.size(), l.align(), new) })
    }
}
