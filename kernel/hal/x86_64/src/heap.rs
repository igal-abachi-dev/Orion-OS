//! Fallible supervisor-only metadata chunks. No allocation before setup
//! publishes the permanent, disjoint prefix of the metadata window.
use core::{
    alloc::{GlobalAlloc, Layout},
    sync::atomic::{AtomicPtr, AtomicUsize, Ordering},
};
use quartz_core::mem::PageRuns;
const WORDS: usize = 256;
const PAGE: usize = 4096;
const CHUNK: u64 = 2 * 1024 * 1024;
static BASE: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());
static PAGES: AtomicUsize = AtomicUsize::new(0);
struct Heap(PageRuns<WORDS>);
pub(crate) fn capacity(bytes: u64) -> u64 {
    (bytes / 16).min((WORDS * 64 * PAGE) as u64) / CHUNK * CHUNK
}
/// # Safety
/// Called once before allocation, for permanently reserved RAM aligned
/// to PAGE and mapped writable NX only in the supervisor window.
pub(crate) unsafe fn publish(base: *mut u8, bytes: u64) {
    BASE.store(base, Ordering::Relaxed);
    PAGES.store(bytes as usize / PAGE, Ordering::Release);
}
#[cfg(feature = "lab")]
pub(crate) fn occupancy() -> (usize, usize) {
    HEAP.0.occupancy(PAGES.load(Ordering::Acquire))
}

// Serialized BSP construction only. The countdown is disarmed on failure
// so destructors always execute with an ordinary allocator.
#[cfg(feature = "lab")]
pub(crate) mod failures {
    use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    pub(crate) fn arm(n: usize) {
        NEXT.store(n, Relaxed)
    }
    pub(crate) fn disarm() -> bool {
        NEXT.swap(0, Relaxed) == 0
    }
    pub(super) fn fail() -> bool {
        NEXT.try_update(Relaxed, Relaxed, |n| n.checked_sub(1)) == Ok(1)
    }
}

#[global_allocator]
static HEAP: Heap = Heap(PageRuns::new());

// SAFETY: Only this allocator manages the published frames. Atomic claims give disjoint
// page runs, aligned for every accepted layout. Release/acquire orders reuse.
// Neither operation allocates recursively or unwinds.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        #[cfg(feature = "lab")]
        if failures::fail() {
            return core::ptr::null_mut();
        }
        if layout.align() > PAGE {
            return core::ptr::null_mut();
        }
        let Some(start) = self
            .0
            .claim(layout.size().div_ceil(PAGE), PAGES.load(Ordering::Acquire))
        else {
            return core::ptr::null_mut();
        };
        BASE.load(Ordering::Relaxed).wrapping_add(start * PAGE)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let base = BASE.load(Ordering::Relaxed);
        let offset = ptr.addr().wrapping_sub(base.addr());
        self.0
            .return_run(offset / PAGE, layout.size().div_ceil(PAGE));
    }
}
