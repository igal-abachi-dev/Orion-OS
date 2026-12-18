//! Orion's UEFI boot loader (`\EFI\BOOT\BOOTX64.EFI`).
//!
//! It does everything that is easier with firmware still around, so the kernel
//! never has to: read files, pick a video mode, calibrate the clock, digest
//! the ACPI tables and build the first page tables. Then it leaves firmware
//! for good and jumps to the kernel with a [`BootInfo`].
#![no_main]
#![no_std]

use abi::{
    AcpiInfo, BOOT_MAGIC, BootInfo, FbInfo, IOAPIC_VA, KSTACK_SIZE, KSTACK_TOP, LAPIC_VA, MAX_REGIONS, MemRegion, PAGE,
    PHYSMAP, prot,
};
use bootcore::{acpi, elf::Elf, paging};
use core::arch::{asm, x86_64::_rdtsc};
use core::time::Duration;
use uefi::boot::{self, AllocateType, MemoryType};
use uefi::mem::memory_map::MemoryMap;
use uefi::prelude::*;
use uefi::proto::console::gop::{GraphicsOutput, PixelFormat};
use uefi::proto::loaded_image::LoadedImage;
use uefi::proto::media::file::{File, FileAttribute, FileInfo, FileMode};
use uefi::proto::media::fs::SimpleFileSystem;
use uefi::table::cfg::ConfigTableEntry;
use uefi::{CStr16, cstr16, println};

/// Memory we hand to the kernel. OS-defined types start at 0x8000_0000.
const KEEP: MemoryType = MemoryType::custom(0x8000_0001);
const MAX_W: usize = 1920;
const MAX_H: usize = 1200;

#[entry]
fn main() -> Status {
    uefi::helpers::init().expect("UEFI helpers");
    println!("Orion OS loader {}", env!("CARGO_PKG_VERSION"));

    let kernel = read_file(cstr16!("\\ORION\\KERNEL.ELF")).expect("\\ORION\\KERNEL.ELF is missing");
    let bootfs = read_file(cstr16!("\\ORION\\BOOTFS.IMG")).expect("\\ORION\\BOOTFS.IMG is missing");
    let config = read_file(cstr16!("\\ORION\\ORION.CFG")).unwrap_or(&mut []);
    println!("kernel {} KiB, boot files {} KiB", kernel.len() / 1024, bootfs.len() / 1024);

    let want = config_value(config, "resolution").and_then(|v| {
        let (w, h) = v.split_once('x')?;
        Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
    });
    let fb = video(want);
    println!("screen {}x{}", fb.width, fb.height);

    let acpi = find_acpi().unwrap_or_default();
    println!("ACPI: {} CPU(s), I/O APIC at {:#x}", acpi.n_cpus.max(1), acpi.ioapics[0].addr);

    let tsc_hz = {
        // SAFETY: RDTSC exists on every x86-64 CPU.
        let t0 = unsafe { _rdtsc() };
        boot::stall(Duration::from_millis(50));
        (unsafe { _rdtsc() } - t0) * 20
    };
    let mut seed = [0u8; 32];
    if let Ok(h) = boot::get_handle_for_protocol::<uefi::proto::rng::Rng>()
        && let Ok(mut rng) = boot::open_protocol_exclusive::<uefi::proto::rng::Rng>(h)
    {
        let _ = rng.get_rng(None, &mut seed);
    }

    // ----- page tables ------------------------------------------------------
    assert!(!la57(), "firmware enabled 5-level paging, which Orion does not support yet");
    let top = ram_top().max(4 << 30).max(fb.base + fb.size);
    let mut m = Tables;
    let root = paging::TableMem::alloc(&mut m).expect("no memory");
    let oom = "out of memory while building page tables";
    paging::map_physmap(&mut m, root, top.next_multiple_of(2 << 20)).expect(oom);

    let elf = Elf::parse(kernel).expect("KERNEL.ELF is not a valid kernel image");
    for s in elf.segments() {
        assert!(s.va >= abi::KERNEL_BASE && s.prot & (prot::W | prot::X) != prot::W | prot::X, "bad kernel segment");
        let base = s.va & !(PAGE - 1);
        let pages = (s.va + s.len - base).div_ceil(PAGE);
        let pa = alloc(pages as usize);
        // SAFETY: `pa` is a fresh allocation of at least `va - base + len` bytes.
        unsafe { core::ptr::copy_nonoverlapping(s.data.as_ptr(), (pa + s.va - base) as *mut u8, s.data.len()) };
        let mut f = paging::G;
        if s.prot & prot::W != 0 {
            f |= paging::W;
        }
        if s.prot & prot::X == 0 {
            f |= paging::NX;
        }
        (0..pages).for_each(|i| paging::map_4k(&mut m, root, base + i * PAGE, pa + i * PAGE, f).expect(oom));
    }
    let rw = paging::W | paging::NX | paging::G;
    let stack = alloc((KSTACK_SIZE / PAGE) as usize);
    for off in (0..KSTACK_SIZE).step_by(PAGE as usize) {
        paging::map_4k(&mut m, root, KSTACK_TOP - KSTACK_SIZE + off, stack + off, rw).expect(oom);
    }
    let uc = rw | paging::PCD | paging::PWT;
    paging::map_4k(&mut m, root, LAPIC_VA, acpi.lapic & !(PAGE - 1), uc).expect(oom);
    for (i, io) in acpi.ioapics.iter().enumerate().filter(|(_, io)| io.addr != 0) {
        paging::map_4k(&mut m, root, IOAPIC_VA + i as u64 * PAGE, io.addr as u64 & !(PAGE - 1), uc).expect(oom);
    }

    // ----- hand-off ----------------------------------------------------------
    let bi_pa = alloc(size_of::<BootInfo>().div_ceil(PAGE as usize));
    let mut info = BootInfo {
        magic: BOOT_MAGIC,
        tsc_hz,
        unix_secs: unix_time(),
        bootfs: bootfs.as_ptr() as u64,
        bootfs_len: bootfs.len() as u64,
        config: config.as_ptr() as u64,
        config_len: config.len() as u64,
        fb,
        acpi,
        seed,
        n_regions: 0,
        regions: [MemRegion::default(); MAX_REGIONS],
    };
    println!("entering kernel");
    // SAFETY: nothing below uses boot services; `println!` is not called again.
    let map = unsafe { boot::exit_boot_services(Some(KEEP)) };
    for d in map.entries() {
        let kind = match d.ty {
            MemoryType::CONVENTIONAL
            | MemoryType::BOOT_SERVICES_CODE
            | MemoryType::BOOT_SERVICES_DATA
            | MemoryType::LOADER_CODE
            | MemoryType::LOADER_DATA => 1,
            KEEP
            | MemoryType::ACPI_RECLAIM
            | MemoryType::ACPI_NON_VOLATILE
            | MemoryType::RUNTIME_SERVICES_CODE
            | MemoryType::RUNTIME_SERVICES_DATA => 2,
            _ => continue,
        };
        let (base, len, n) = (d.phys_start, d.page_count * PAGE, info.n_regions as usize);
        if n > 0 && info.regions[n - 1].kind == kind && info.regions[n - 1].base + info.regions[n - 1].len == base {
            info.regions[n - 1].len += len;
        } else if n < MAX_REGIONS {
            info.regions[n] = MemRegion { base, len, kind };
            info.n_regions += 1;
        }
    }
    core::mem::forget(map);
    // SAFETY: the new tables identity-map this code, map the kernel with the
    // permissions it was linked for, and map its stack; `bi_pa` is our own
    // allocation and is reached through the physical map by the kernel.
    unsafe {
        core::ptr::write(bi_pa as *mut BootInfo, info);
        asm!(
            "cli",
            "mov ecx, 0xC0000080", // EFER.NXE: our tables use the NX bit
            "rdmsr",
            "or eax, 0x800",
            "wrmsr",
            "mov cr3, r8",
            "mov rsp, r9",
            "xor ebp, ebp",
            "jmp r10",
            // Fixed registers: RDMSR/WRMSR clobber eax, ecx and edx.
            in("r8") root,
            in("r9") KSTACK_TOP - 8,
            in("r10") elf.entry,
            in("rdi") PHYSMAP + bi_pa,
            options(noreturn)
        )
    }
}

fn alloc(pages: usize) -> u64 {
    let p = boot::allocate_pages(AllocateType::AnyPages, KEEP, pages).expect("out of memory");
    // SAFETY: freshly allocated, `pages` long, exclusively ours.
    unsafe { core::ptr::write_bytes(p.as_ptr(), 0, pages * PAGE as usize) };
    p.as_ptr() as u64
}

/// Page-table memory while the firmware's identity map is still active.
struct Tables;
impl paging::TableMem for Tables {
    fn alloc(&mut self) -> Option<u64> {
        Some(alloc(1))
    }
    fn read(&self, pa: u64) -> u64 {
        // SAFETY: only called on entries of tables returned by `alloc`.
        unsafe { (pa as *const u64).read() }
    }
    fn write(&mut self, pa: u64, v: u64) {
        // SAFETY: as above.
        unsafe { (pa as *mut u64).write(v) }
    }
}

fn read_file(path: &CStr16) -> Option<&'static mut [u8]> {
    let device = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle()).ok()?.device()?;
    let mut fs = boot::open_protocol_exclusive::<SimpleFileSystem>(device).ok()?;
    let mut f = fs.open_volume().ok()?.open(path, FileMode::Read, FileAttribute::empty()).ok()?.into_regular_file()?;
    #[repr(align(8))]
    struct Buf([u8; 512]);
    let mut b = Buf([0; 512]);
    let len = f.get_info::<FileInfo>(&mut b.0).ok()?.file_size() as usize;
    let pa = alloc(len.div_ceil(PAGE as usize).max(1));
    // SAFETY: zero-initialised, never freed, not aliased.
    let buf = unsafe { core::slice::from_raw_parts_mut(pa as *mut u8, len) };
    let mut at = 0;
    while at < len {
        match f.read(&mut buf[at..]) {
            Ok(0) | Err(_) => return None,
            Ok(n) => at += n,
        }
    }
    Some(buf)
}

fn config_value<'a>(cfg: &'a [u8], key: &str) -> Option<&'a str> {
    core::str::from_utf8(cfg).ok()?.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then_some(v.trim())
    })
}

fn video(want: Option<(usize, usize)>) -> FbInfo {
    let h = boot::get_handle_for_protocol::<GraphicsOutput>().expect("no UEFI graphics output");
    let mut gop = boot::open_protocol_exclusive::<GraphicsOutput>(h).expect("graphics output is busy");
    let usable = |f: PixelFormat| matches!(f, PixelFormat::Rgb | PixelFormat::Bgr);
    let cur = gop.current_mode_info();
    let fits = |(w, h): (usize, usize)| w <= MAX_W && h <= MAX_H;
    // Keep the firmware's choice (usually the panel's native mode) when it is
    // reasonable; software compositing above 1920x1200 is too slow for now.
    if want.is_some_and(|w| w != cur.resolution()) || !fits(cur.resolution()) || !usable(cur.pixel_format()) {
        let best = gop
            .modes()
            .filter(|m| usable(m.info().pixel_format()))
            .filter(|m| want.map_or(fits(m.info().resolution()), |w| m.info().resolution() == w))
            .max_by_key(|m| m.info().resolution().0 * m.info().resolution().1);
        if let Some(m) = best {
            let _ = gop.set_mode(&m);
        }
    }
    let i = gop.current_mode_info();
    assert!(usable(i.pixel_format()), "the firmware offers no linear framebuffer");
    let (width, height) = i.resolution();
    let mut fb = gop.frame_buffer();
    FbInfo {
        base: fb.as_mut_ptr() as u64,
        size: fb.size() as u64,
        width: width as u32,
        height: height as u32,
        stride: i.stride() as u32,
        format: (i.pixel_format() == PixelFormat::Rgb) as u32,
    }
}

fn find_acpi() -> Option<AcpiInfo> {
    let rsdp = uefi::system::with_config_table(|t| {
        let find = |g| t.iter().find(|e| e.guid == g).map(|e| e.address as u64);
        find(ConfigTableEntry::ACPI2_GUID).or_else(|| find(ConfigTableEntry::ACPI_GUID))
    })?;
    acpi::parse(rsdp, &mut |pa, buf| {
        // SAFETY: addresses come from firmware tables, which are identity
        // mapped and stay readable until the kernel reclaims them.
        unsafe { core::ptr::copy_nonoverlapping(pa as *const u8, buf.as_mut_ptr(), buf.len()) }
    })
}

fn ram_top() -> u64 {
    let map = boot::memory_map(MemoryType::LOADER_DATA).expect("memory map");
    map.entries()
        .filter(|d| !matches!(d.ty, MemoryType::RESERVED | MemoryType::MMIO | MemoryType::MMIO_PORT_SPACE))
        .map(|d| d.phys_start + d.page_count * PAGE)
        .max()
        .unwrap_or(0)
}

fn unix_time() -> u64 {
    let Ok(t) = uefi::runtime::get_time() else { return 0 };
    let (y, m, d) = (t.year() as i64, t.month() as i64, t.day() as i64);
    // Days from civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    (days * 86_400 + t.hour() as i64 * 3600 + t.minute() as i64 * 60 + t.second() as i64).max(0) as u64
}

fn la57() -> bool {
    let cr4: u64;
    // SAFETY: reading CR4 at ring 0 has no side effects.
    unsafe { asm!("mov {}, cr4", out(reg) cr4) };
    cr4 & 1 << 12 != 0
}
