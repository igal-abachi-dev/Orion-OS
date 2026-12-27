//! The loader is trusted for the existence of the HHDM and the initial
//! map response, pointer vector and entries. No other addresses are
//! followed until the containing physical descriptor has been checked.
use core::ptr::read_volatile;
use quartz_boot::{
    memory::normalize,
    platform::{Cpu, MAX_CPUS, Module, Platform},
    *,
};
type Result<T> = core::result::Result<T, &'static str>;
pub(super) const MAX: usize = 512;
const ZERO: Region = Region {
    base: Phys(0),
    bytes: 0,
};
#[derive(Clone, Copy)]
struct Entry {
    region: Region,
    kind: u64,
}
pub struct State {
    pub info: BootInfo,
    pub archive: &'static [u8],
    pub spans: [Region; MAX * 2],
    pub platform: Platform,
    map: Map,
}
struct Map {
    rows: [Entry; MAX],
    n: usize,
    h: Virt,
}
// SAFETY: Only linker symbol addresses are used to measure the loaded ELF.
unsafe extern "C" {
    static __image_start: u8;
    static __image_end: u8;
}

fn address(a: u64, len: u64) -> Result<()> {
    if a < 0xffff800000000000 || !a.is_multiple_of(8) || a.checked_add(len).is_none() {
        return Err("pointer");
    }
    Ok(())
}

/// Only used during negotiated BSP entry for initialized aligned 64-bit
/// loader fields. Limine guarantees these root objects are resident.
unsafe fn root(a: u64) -> Result<u64> {
    address(a, 8)?;
    // SAFETY: Caller supplies a protocol-owned field, mapped until loader reclaim.
    Ok(unsafe { read_volatile(a as *const u64) })
}
impl Map {
    fn check(&self, a: u64, len: u64, kinds: &[u64]) -> Result<Region> {
        let base = a.checked_sub(self.h.0).ok_or("hhdm")?;
        let r = Region {
            base: Phys(base),
            bytes: len,
        };
        let end = r.end().map_err(|_| "length")?;
        r.direct(self.h).map_err(|_| "direct")?;
        if self.rows[..self.n].iter().any(|e| {
            kinds.contains(&e.kind)
                && base >= e.region.base.0
                && end <= e.region.base.0 + e.region.bytes
        }) {
            Ok(r)
        } else {
            Err("unmapped")
        }
    }
    fn field(&self, a: u64, off: u64) -> Result<u64> {
        let p = a.checked_add(off).ok_or("offset")?;
        self.check(p, 8, &[5])?;
        // SAFETY: Only initialized protocol words in reserved bootloader memory
        // are requested here. root additionally checks canonicality and alignment.
        unsafe { root(p) }
    }
}

impl State {
    /// # Safety
    /// The caller must identify an initialized immutable firmware table,
    /// excluding MMIO and any record with concurrent firmware writers.
    pub(super) unsafe fn acpi(&self, phys: u64, len: usize) -> Result<&[u8]> {
        let a = self.map.h.0.checked_add(phys).ok_or("acpi address")?;
        self.map.check(a, len as u64, &[2, 3, 8])?;
        if len > 1 << 20 {
            return Err("acpi size");
        }
        // SAFETY: Bounded immutable firmware table contained in a mapped ACPI
        // region. No firmware services or table writers run during early boot.
        Ok(unsafe { core::slice::from_raw_parts(a as *const u8, len) })
    }
}
#[cfg(not(feature = "lab"))]
pub fn stage() -> u8 {
    0
}
#[cfg(feature = "lab")]
pub fn stage() -> u8 {
    // SAFETY: Byte 62 of the mapped immutable identity is the test stage.
    unsafe { read_volatile((&raw const super::RUN).cast::<u8>().add(62)) }
}
#[cfg(not(feature = "lab"))]
pub fn fault() -> u8 {
    0
}
#[cfg(feature = "lab")]
pub fn fault() -> u8 {
    // SAFETY: Byte 63 is reserved for fault injection in the immutable R field.
    unsafe { read_volatile((&raw const super::RUN).cast::<u8>().add(63)) }
}

/// # Safety
/// BSP only, once, with the negotiated loader root objects still resident.
/// The trusted loader provides a truthful map and initialized fields in
/// every requested response, including the pointer vectors. Module bytes
/// and the 36-byte Q35 ACPI 2+ RSDP are immutable, mapped, and disjoint
/// from writable image storage. No AP or firmware writes them.
pub unsafe fn take(tag: *const [u64; 3], requests: *const Requests) -> Result<&'static State> {
    // SAFETY: Called once by BSP after loader writes end. The base record
    // contains only integers. No response pointer is followed here.
    let base = unsafe { read_volatile(tag) };
    let q = negotiate(base, || {
        // SAFETY: All request fields are initialized integers, owned by BSP now.
        unsafe { read_volatile(requests) }
    })
    .map_err(|_| "revision")?;
    let (h, rows, n);
    // SAFETY: Negotiated HHDM and map responses are trusted roots. Each read
    // checks address alignment and bounds before accessing a protocol field.
    unsafe {
        address(q.direct.response.0, 16)?;
        h = Virt(root(q.direct.response.0 + 8)?);
        let p = q.map.response.0;
        address(p, 24)?;
        n = root(p + 8)? as usize;
        rows = root(p + 16)?;
    }
    if !(1..=MAX).contains(&n) {
        return Err("count");
    }
    address(rows, (n * 8) as u64)?;
    let mut map = Map {
        h,
        n,
        rows: [Entry {
            region: ZERO,
            kind: 0,
        }; MAX],
    };
    let mut ram = [ZERO; MAX];
    let mut reserved = [ZERO; MAX + 3];
    let (mut nr, mut ns) = (0, 0);
    for (i, slot) in map.rows[..n].iter_mut().enumerate() {
        // SAFETY: i is bounded by the negotiated root vector count. Limine
        // supplies three initialized u64 fields at each aligned entry address.
        let (base, mut bytes, kind) = unsafe {
            let p = root(rows + i as u64 * 8)?;
            address(p, 24)?;
            (root(p)?, root(p + 8)?, root(p + 16)?)
        };
        if i == 0 && fault() == 1 {
            bytes = 0;
        }
        let region = Region {
            base: Phys(base),
            bytes,
        };
        region.end().map_err(|_| "range")?;
        *slot = Entry { region, kind };
        if kind == 0 {
            ram[nr] = region;
            nr += 1;
        } else {
            reserved[ns] = region;
            ns += 1;
        }
    }
    let kernel_base = map.field(q.kernel.response.0, 8)?;
    let start = (&raw const __image_start) as u64;
    if map.field(q.kernel.response.0, 16)? != start
        || start < 0xffff_ffff_8000_0000
        || !start.is_multiple_of(4096)
    {
        return Err("kernel base");
    }
    let kernel = map.check(
        h.0.checked_add(kernel_base).ok_or("kernel")?,
        (&raw const __image_end) as u64 - start,
        &[6],
    )?;
    let p = q.modules.response.0;
    if map.field(p, 8)? != 1 {
        return Err("module count");
    }
    let m = map.field(map.field(p, 16)?, 0)?;
    let a = map.field(m, 8)?;
    let len = map.field(m, 16)?;
    if len > archive::MAX_BYTES as u64 {
        return Err("archive size");
    }
    let module = map.check(a, len, &[6])?;
    if module.base.0 < kernel.end().map_err(|_| "kernel")?
        && kernel.base.0 < module.end().map_err(|_| "module")?
    {
        return Err("alias");
    }
    // SAFETY: Single bounded module in mapped executable/module RAM, disjoint
    // from the writable kernel, permanently reserved from the frame pool.
    // Every private root retains this immutable module at the same RO/NX VA.
    let blob = unsafe { core::slice::from_raw_parts(a as *const u8, len as usize) };
    // SAFETY: The linker reserves this complete 32-byte field just beyond
    // RUN in the read-only segment, stamped before the kernel is loaded.
    let expected = unsafe { core::ptr::read_volatile(&raw const super::MODULE_DIGEST) };
    if archive::digest(blob) != expected {
        return Err("module digest");
    }
    archive::Archive::parse(blob)
        .map_err(|_| "archive")?
        .get("init")
        .ok_or("init")?;
    let mut cpus = [Cpu::default(); MAX_CPUS];
    let mp = q.mp.response.0;
    let count = if mp == 0 {
        0
    } else {
        map.field(mp, 16)? as usize
    };
    if count > MAX_CPUS {
        return Err("cpus");
    }
    for (i, cpu) in cpus[..count].iter_mut().enumerate() {
        let p = map.field(map.field(mp, 24)?, 8 * i as u64)?;
        let ids = map.field(p, 0)?;
        *cpu = Cpu {
            hardware_id: (ids >> 32) as u32,
            processor_id: ids as u32,
            record: map.check(p, 32, &[5])?,
        };
    }
    let fb = q.display.response.0;
    let display = if fb != 0 && map.field(fb, 8)? > 0 {
        let p = map.field(map.field(fb, 16)?, 0)?;
        let pitch = map.field(p, 24)?;
        let height = map.field(p, 16)?;
        let memory = map.check(
            map.field(p, 0)?,
            pitch.checked_mul(height).ok_or("pitch")?,
            &[7],
        )?;
        let fields = map.field(p, 32)?.to_le_bytes();
        if fields[2] != 1 || fields[1] != 0 {
            return Err("format");
        }
        map.check(p, 41, &[5])?;
        // SAFETY: Final blue shift is an initialized byte in the checked descriptor.
        let blue = unsafe { read_volatile((p + 40) as *const u8) };
        Some(Framebuffer {
            memory,
            pitch,
            width: map.field(p, 8)?.try_into().map_err(|_| "width")?,
            height: height.try_into().map_err(|_| "height")?,
            bpp: fields[0],
            channels: [fields[3], fields[4], fields[5], fields[6], fields[7], blue],
            reserved: 0,
        })
    } else {
        None
    };
    let rsdp = if q.rsdp.response.0 != 0 {
        let a = map.field(q.rsdp.response.0, 8)?;
        let r = map.check(a, 36, &[2, 3, 8])?;
        // SAFETY: Checked mapped immutable firmware record, never reclaimed here.
        Some((r, unsafe {
            core::slice::from_raw_parts(a as *const u8, 36)
        }))
    } else {
        None
    };
    let platform = Platform::copy(
        &[Module {
            memory: module,
            available: len,
        }],
        &cpus[..count],
        display,
        rsdp,
    )
    .map_err(|_| "platform")?;
    reserved[ns] = kernel;
    reserved[ns + 1] = module;
    ns += 2;
    if let Some(f) = display {
        reserved[ns] = f.memory;
        ns += 1;
    }
    let mut spans = [ZERO; MAX * 2];
    let usable = normalize(&ram[..nr], &reserved[..ns], h, &mut spans).map_err(|_| "normalize")?;
    let pages: u64 = usable.iter().map(|s| s.bytes / 4096).sum();
    if pages == 0 {
        return Err("empty");
    }
    let info = BootInfo {
        version: 0,
        size: core::mem::size_of::<BootInfo>() as u16,
        flags: 0,
        direct_map: h,
        kernel,
        archive: module,
        platform: rsdp.map_or(ZERO, |x| x.0),
        framebuffer: display.unwrap_or_default(),
        ranges: Virt(0),
        cpus: Virt(0),
        range_count: usable.len() as u32,
        cpu_count: count as u32,
    };
    static mut STORAGE: core::mem::MaybeUninit<State> = core::mem::MaybeUninit::uninit();
    // SAFETY: Single BSP, called once before interrupts. Storage in kernel BSS
    // is reserved forever. Complete every write before publishing shared access.
    let state = unsafe {
        let dst = (&raw mut STORAGE).cast::<State>();
        dst.write(State {
            archive: blob,
            info,
            spans,
            platform,
            map,
        });
        (*dst).info.ranges = Virt((*dst).spans.as_ptr() as u64);
        (*dst).info.cpus = Virt((*dst).platform.cpus().as_ptr() as u64);
        &*dst
    };
    if state.info.platform.bytes != 0 {
        // SAFETY: This exact Q35 RSDP was validated above and is immutable
        // for the entire boot phase under the entry contract.
        unsafe {
            state.acpi(state.info.platform.base.0, 36)?;
        }
    }
    super::serial::line(format_args!("[QZ:MEM] pages={pages}"));
    // The lab compares placements across boots of one build. Never log
    // the virtual address, and do not emit this tag on normal boots.
    #[cfg(feature = "lab")]
    if fault() == 10 {
        if start == 0xffff_ffff_8000_0000 {
            return Err("unslid kernel");
        }
        let tag = archive::digest(&start.to_le_bytes());
        super::serial::line(format_args!(
            "[QZ:KASLR] tag={:016x}",
            u64::from_le_bytes(tag[..8].try_into().unwrap())
        ));
    }
    let mut hex = [0; 64];
    for (p, b) in hex
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(archive::digest(blob))
    {
        let digits = b"0123456789abcdef";
        *p = [digits[(b >> 4) as usize], digits[(b & 15) as usize]];
    }
    super::serial::line(format_args!(
        "[QZ:ARCHIVE] {}",
        core::str::from_utf8(&hex).map_err(|_| "digest")?
    ));
    Ok(state)
}
