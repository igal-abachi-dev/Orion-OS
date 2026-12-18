//! BootInfo ABI shared between the UEFI loader and the microkernel.
//!
//! This structure is constructed by the bootloader after ExitBootServices
//! and passed to the kernel entry point. It must remain `repr(C)` and
//! free of heap allocations.

#![no_std]

/// Physical memory region types reported by UEFI.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryKind {
    Usable = 1,
    Reserved = 2,
    AcpiReclaimable = 3,
    AcpiNvs = 4,
    BadMemory = 5,
    Bootloader = 6,
    Kernel = 7,
    Framebuffer = 8,
}

/// A single physical memory region.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MemoryRegion {
    pub start: u64,
    pub len: u64,
    pub kind: MemoryKind,
}

/// Framebuffer description (from GOP).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FramebufferInfo {
    pub addr: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32, // pixels per scanline
    pub bytes_per_pixel: u8,
    pub _pad: [u8; 3],
}

/// Maximum number of memory regions we accept from the loader.
pub const MAX_MEMORY_REGIONS: usize = 128;

/// The structure handed from bootloader → kernel.
#[repr(C)]
pub struct BootInfo {
    pub magic: u64,
    pub version: u32,
    pub flags: u32,

    pub memory_regions: [MemoryRegion; MAX_MEMORY_REGIONS],
    pub memory_region_count: u32,

    pub framebuffer: Option<FramebufferInfo>,

    /// Physical address of RSDP (ACPI 1.0/2.0).
    pub rsdp_addr: u64,

    /// Higher-half offset used by the kernel (if any).
    pub physical_memory_offset: u64,
}

impl BootInfo {
    pub const MAGIC: u64 = 0x4E4F56414F530001; // "NOVAS\0\0\1"
    pub const VERSION: u32 = 1;

    pub fn is_valid(&self) -> bool {
        self.magic == Self::MAGIC && self.version == Self::VERSION
    }
}
