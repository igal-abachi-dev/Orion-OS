//! Fallible kernel metadata only. Boot maps these pages supervisor RW/NX
//! and excludes the linked image from all frame allocation and user grants.
use core::alloc::{GlobalAlloc, Layout};
use quartz_core::mem::PageRuns;
const WORDS: usize = 16;
const PAGE: usize = 4096;
#[repr(C, align(4096))]
struct Storage([u8; WORDS * 64 * PAGE]);
static mut STORAGE: Storage = Storage([0; WORDS * 64 * PAGE]);
struct Heap(PageRuns<WORDS>);

#[global_allocator]
static HEAP: Heap = Heap(PageRuns::new());

// SAFETY: Only this allocator manages STORAGE. Atomic claims give disjoint
// page runs, aligned for every accepted layout. Release/acquire orders reuse.
// Neither operation allocates recursively or unwinds.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() > PAGE {
            return core::ptr::null_mut();
        }
        let Some(start) = self.0.take(layout.size().div_ceil(PAGE)) else {
            return core::ptr::null_mut();
        };
        (&raw mut STORAGE).cast::<u8>().wrapping_add(start * PAGE)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let base = (&raw mut STORAGE).cast::<u8>();
        let offset = ptr.addr().wrapping_sub(base.addr());
        self.0.release(offset / PAGE, layout.size().div_ceil(PAGE));
    }
}
