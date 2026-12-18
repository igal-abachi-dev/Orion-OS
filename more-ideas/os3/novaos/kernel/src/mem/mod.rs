//! Physical and virtual memory management.
//!
//! Physical frames are handed from the UEFI memory map into a
//! simple free-list / bitmap allocator. Those frames are then
//! wrapped as Untyped capabilities.

use bootinfo::BootInfo;

/// Initialize the physical memory allocator from BootInfo.
pub fn init(_boot_info: &BootInfo) {
    // TODO:
    // - walk memory_regions
    // - collect usable frames
    // - create the root Untyped covering all usable RAM
    // - set up a higher-half direct map if desired
}

/// Allocate a contiguous run of physical frames (early boot only).
/// Returns physical address or None.
pub fn alloc_frames(_count: usize) -> Option<u64> {
    None // stub
}
