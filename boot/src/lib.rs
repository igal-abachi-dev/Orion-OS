//! Quartz binding v0 for Limine base revision 5 and the owned handoff.
#![no_std]
#![forbid(unsafe_code)]

pub mod acpi;
pub mod speculation;
pub mod xstate;
pub const START: [u64; 4] = [
    0xf6b8f4b39de7d1ae,
    0xfab91a6940fcb9cf,
    0x785c6ed015d3e316,
    0x181e920a7852b9d9,
];
pub const END: [u64; 2] = [0xadc0e0531bb10d03, 0x9572709f31764c62];
pub const BASE: [u64; 3] = [0xf9562b2d5c95a6c8, 0x6a7b384944536bdc, 5];

#[derive(Debug, PartialEq, Eq)]
pub struct UnsupportedRevision;

/// Only the negotiated loader may supply response addresses.
pub fn negotiate<T>(tag: [u64; 3], read: impl FnOnce() -> T) -> Result<T, UnsupportedRevision> {
    if tag != [BASE[0], BASE[2], 0] {
        return Err(UnsupportedRevision);
    }
    Ok(read())
}

#[repr(C)]
pub struct Request {
    pub id: [u64; 4],
    pub revision: u64,
    pub response: Virt,
}
impl Request {
    const fn new(a: u64, b: u64) -> Self {
        Self {
            id: [0xc7b1dd30df4c8b88, 0x0a82e883a194f07b, a, b],
            revision: 0,
            response: Virt(0),
        }
    }
}
/// Revision-zero requests only. MP needs an additional flags word.
#[repr(C)]
pub struct Requests {
    pub map: Request,
    pub direct: Request,
    pub kernel: Request,
    pub modules: Request,
    pub display: Request,
    pub rsdp: Request,
    pub mp: Request,
    pub flags: u64,
}
pub const REQUESTS: Requests = Requests {
    map: Request::new(0x67cf3d9d378a806f, 0xe304acdfc50c3c62),
    direct: Request::new(0x48dcf1cb8ad2b852, 0x63984e959a98244b),
    kernel: Request::new(0x71ba76863cc55f63, 0xb2644a48c516a487),
    modules: Request::new(0x3e7e279702be32af, 0xca1c4f3bd1280cee),
    display: Request::new(0x9d5827dcd881dd75, 0xa3148604f6fab11b),
    rsdp: Request::new(0xc5e77b6b397e7b43, 0x27637845accdcf3c),
    mp: Request::new(0x95a67b819a1b857e, 0xa0b61b723b6a73e0),
    flags: 0,
};

#[repr(transparent)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Phys(pub u64);
#[repr(transparent)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Virt(pub u64);
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Region {
    pub base: Phys,
    pub bytes: u64,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Framebuffer {
    pub memory: Region,
    pub width: u32,
    pub height: u32,
    pub pitch: u64,
    pub bpp: u8,
    pub channels: [u8; 6],
    pub reserved: u8,
}
/// All storage belongs to Quartz. Array addresses refer to reserved kernel
/// memory, never to Limine response lists. Zero counts denote empty lists.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BootInfo {
    pub version: u16,
    pub size: u16,
    pub flags: u32,
    pub direct_map: Virt,
    pub kernel: Region,
    pub archive: Region,
    pub platform: Region,
    pub framebuffer: Framebuffer,
    pub ranges: Virt,
    pub cpus: Virt,
    pub range_count: u32,
    pub cpu_count: u32,
}
pub mod archive;
pub mod display;
pub mod memory;
pub mod platform;
