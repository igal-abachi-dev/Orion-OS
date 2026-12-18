//! Kernel heap: dlmalloc over one region carved out of RAM at boot. The size
//! is fixed, so kernel memory use is bounded by construction.
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use dlmalloc::{Allocator, Dlmalloc};

static NEXT: AtomicUsize = AtomicUsize::new(0);
static END: AtomicUsize = AtomicUsize::new(0);

struct Region;
// SAFETY: hands out each byte of [NEXT, END) at most once and never takes
// memory back, which is all dlmalloc requires.
unsafe impl Allocator for Region {
    fn alloc(&self, size: usize) -> (*mut u8, usize, u32) {
        let at = NEXT.load(Relaxed);
        let size = size.next_multiple_of(4096);
        if at + size > END.load(Relaxed) {
            return (core::ptr::null_mut(), 0, 0);
        }
        NEXT.store(at + size, Relaxed);
        (at as *mut u8, size, 0)
    }
    fn remap(&self, _: *mut u8, _: usize, _: usize, _: bool) -> *mut u8 {
        core::ptr::null_mut()
    }
    fn free_part(&self, _: *mut u8, _: usize, _: usize) -> bool {
        false
    }
    fn free(&self, _: *mut u8, _: usize) -> bool {
        false
    }
    fn can_release_part(&self, _: u32) -> bool {
        false
    }
    fn allocates_zeros(&self) -> bool {
        false
    }
    fn page_size(&self) -> usize {
        4096
    }
}

struct Heap(UnsafeCell<Dlmalloc<Region>>);
// SAFETY: the kernel runs with interrupts disabled on a single CPU and is
// never re-entered, so the cell is never accessed concurrently.
unsafe impl Sync for Heap {}

#[global_allocator]
static HEAP: Heap = Heap(UnsafeCell::new(Dlmalloc::new_with_allocator(Region)));

// SAFETY: forwards to dlmalloc under the exclusivity argument above.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        unsafe { (*self.0.get()).malloc(l.size(), l.align()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { (*self.0.get()).free(p, l.size(), l.align()) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        unsafe { (*self.0.get()).realloc(p, l.size(), l.align(), new) }
    }
}

/// # Safety
/// `[base, base + len)` must be mapped, writable and used by nobody else.
pub unsafe fn init(base: usize, len: usize) {
    NEXT.store(base, Relaxed);
    END.store(base + len, Relaxed);
}
