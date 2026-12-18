//! The Orion kernel binary: a thin, privileged shell around `kcore`.
//!
//! Unsafe code is denied crate-wide and allowed back only in the modules that
//! touch the machine: `arch` (CPU, interrupts, page tables), `heap`, and one
//! pixel-writing function in `console`.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

#[allow(unsafe_code)]
mod arch;
mod console;
#[allow(unsafe_code)]
mod heap;
mod rng;

use abi::{BootInfo, PAGE, cache, rights};
use alloc::{format, vec::Vec};
use bootcore::{bootfs::BootFs, elf::Elf};
use kcore::{Frames, Kernel};

/// Called by `arch::_start` with the machine in a known state and a heap.
fn boot(info: &'static BootInfo, heap: (u64, u64)) -> Kernel<arch::Machine> {
    let regions = &info.regions[..info.n_regions as usize];
    let top = regions.iter().map(|r| r.base + r.len).max().unwrap_or(0);
    let mut frames = Frames::new(top);
    for r in regions {
        // The heap was cut from the end of one free region.
        let len = if r.base + r.len == heap.0 + heap.1 && r.kind == 1 { r.len - heap.1 } else { r.len };
        frames.add_ram(r.base, len, r.kind == 1);
        frames.add_ram(r.base + len, r.len - len, false);
    }

    let mut k = Kernel::new(arch::Machine::new(info), frames);
    let mib = k.frames.total() * PAGE >> 20;
    arch::print(&format!(
        "Orion kernel {} | {} MiB free | heap {} MiB | TSC {} MHz | {}\n",
        env!("CARGO_PKG_VERSION"),
        mib,
        heap.1 >> 20,
        info.tsc_hz / 1_000_000,
        k.hal.features(),
    ));

    let fs = BootFs::new(arch::phys_slice(info.bootfs, info.bootfs_len)).expect("boot archive is corrupt");
    let init = Elf::parse(fs.find("init").expect("no init in boot archive")).expect("init is not a valid program");
    let segs: Vec<_> = init.segments().map(|s| (s.va, s.data, s.len, s.prot)).collect();

    let (fb, a) = (&info.fb, &info.acpi);
    let args = format!(
        "fb={}x{}x{}x{} ecam={:#x},{},{} bootfs={} config={}",
        fb.width, fb.height, fb.stride, fb.format, a.ecam_base, a.ecam_bus_start, a.ecam_bus_end, info.bootfs_len,
        info.config_len,
    );
    let fb_page = fb.base & !(PAGE - 1);
    let mut extra = alloc::vec![
        ("framebuffer", fb_page, fb.size, cache::WC, rights::READ | rights::WRITE),
        ("bootfs", info.bootfs, info.bootfs_len, cache::WB, rights::READ),
    ];
    if info.config_len > 0 {
        extra.push(("config", info.config, info.config_len, cache::WB, rights::READ));
    }
    k.spawn_root(init.entry, &segs, &extra, &args).expect("cannot start init");
    k
}
