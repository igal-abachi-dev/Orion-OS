//! The contract between the boot loader, the kernel and user space.
//!
//! Everything here is plain data: system-call numbers, error codes, capability
//! rights, the IPC control block, the boot hand-off structure and the process
//! start-up block. Both sides of every boundary compile against this one file.
#![no_std]
#![forbid(unsafe_code)]

pub const PAGE: u64 = 4096;

/// System call numbers. Convention: `rax` = number, arguments in
/// `rdi, rsi, rdx, r10, r8, r9`; result in `rax` (negative = [`Error`]),
/// optional second result in `rdx`.
pub mod nr {
    pub const LOG: u64 = 0; // (res, ptr, len)
    pub const CLOCK: u64 = 1; // (0 = monotonic ns, 1 = unix ns)
    pub const RANDOM: u64 = 2; // (ptr, len)
    pub const CLOSE: u64 = 3; // (h)
    pub const MINT: u64 = 4; // (h, rights, badge) -> h'
    pub const REVOKE: u64 = 5; // (h) kills every capability minted from h
    pub const INFO: u64 = 6; // (h) -> kind, rights
    pub const EP_CREATE: u64 = 8;
    pub const CALL: u64 = 9; // (ep, *IpcBuf, deadline)
    pub const RECV: u64 = 10; // (ep, notif|0, *IpcBuf, deadline)
    pub const REPLY: u64 = 11; // (reply, *IpcBuf)
    pub const NOTIF_CREATE: u64 = 12;
    pub const SIGNAL: u64 = 13; // (notif, bits)
    pub const WAIT: u64 = 14; // (notif, deadline) -> 0, bits
    pub const MEM_CREATE: u64 = 16; // (len, flags)
    pub const MEM_PHYS: u64 = 17; // (res, pa, len, cache)
    pub const MEM_MAP: u64 = 18; // (proc|0, mem, va|0, off, len, prot) -> va
    pub const MEM_UNMAP: u64 = 19; // (va)
    pub const MEM_PADDR: u64 = 20; // (res, mem, off) -> pa
    pub const MEM_SIZE: u64 = 21; // (mem) -> bytes
    pub const PROC_CREATE: u64 = 24; // (name, len, page_limit, prio)
    pub const PROC_GRANT: u64 = 25; // (proc, h) -> handle value in the child
    pub const THREAD_START: u64 = 26; // (proc, entry, sp, arg)
    pub const PROC_KILL: u64 = 27; // (proc)
    pub const PROC_WATCH: u64 = 28; // (proc, notif, bits)
    pub const PROC_STATUS: u64 = 29; // (proc) -> 1 if alive, code
    pub const EXIT: u64 = 30; // (code)
    pub const YIELD: u64 = 32;
    pub const IRQ_CREATE: u64 = 34; // (res, isa_irq_or_gsi, flags)
    pub const MSI_CREATE: u64 = 35; // (res) -> h, (addr << 32 | data)
    pub const IRQ_BIND: u64 = 36; // (irq, notif, bits)
    pub const IRQ_ACK: u64 = 37; // (irq)
    pub const PORTS_CREATE: u64 = 40; // (res, base, len)
    pub const PORT_IN: u64 = 41; // (ports, off, width)
    pub const PORT_OUT: u64 = 42; // (ports, off, width, val)
    pub const SYS_STAT: u64 = 44; // (res, what, ptr, len) -> bytes
    pub const POWER: u64 = 45; // (res, op)
}

/// Operations for [`nr::POWER`].
pub mod power {
    pub const OFF: u64 = 0;
    pub const REBOOT: u64 = 1;
    /// Stop the kernel's early text console (the compositor owns the screen).
    pub const CONSOLE_OFF: u64 = 2;
}

/// Selectors for [`nr::SYS_STAT`].
pub mod stat {
    /// Array of [`crate::ProcStat`] records.
    pub const PROCS: u64 = 0;
    /// Four `u64`: total pages, free pages, uptime ns, idle ns.
    pub const MEMORY: u64 = 1;
    /// The most recent part of the kernel log, as text.
    pub const KLOG: u64 = 2;
}

/// Flags for `MEM_CREATE`.
pub mod memflag {
    /// Physically contiguous (for device DMA).
    pub const CONTIG: u64 = 1;
}

/// Cache attribute for `MEM_PHYS`.
pub mod cache {
    pub const WB: u64 = 0;
    pub const WC: u64 = 1;
    pub const UC: u64 = 2;
}

/// Mapping protection bits.
pub mod prot {
    pub const R: u64 = 1;
    pub const W: u64 = 2;
    pub const X: u64 = 4;
}

/// Flags for `IRQ_CREATE`.
pub mod irqflag {
    /// Treat the number as an ISA IRQ and apply ACPI overrides.
    pub const ISA: u64 = 1;
    pub const LEVEL: u64 = 2;
    pub const ACTIVE_LOW: u64 = 4;
}

/// Capability rights. Minting can only clear bits, never set them.
pub mod rights {
    pub const READ: u32 = 1 << 0;
    pub const WRITE: u32 = 1 << 1;
    pub const EXEC: u32 = 1 << 2;
    pub const SEND: u32 = 1 << 3;
    pub const RECV: u32 = 1 << 4;
    /// May be minted (duplicated or attenuated).
    pub const DUP: u32 = 1 << 5;
    /// May be transferred to another process.
    pub const GRANT: u32 = 1 << 6;
    /// Control: kill/configure a process, revoke descendants.
    pub const MANAGE: u32 = 1 << 7;
    // Bits that only mean something on the root `Resource` object.
    pub const RES_IRQ: u32 = 1 << 8;
    pub const RES_MMIO: u32 = 1 << 9;
    pub const RES_PORT: u32 = 1 << 10;
    pub const RES_DMA: u32 = 1 << 11;
    pub const RES_INFO: u32 = 1 << 12;
    pub const RES_POWER: u32 = 1 << 13;
    pub const RES_LOG: u32 = 1 << 14;
    pub const ALL: u32 = (1 << 15) - 1;
}

/// Object kinds reported by `INFO`.
pub mod kind {
    pub const PROC: u64 = 1;
    pub const ENDPOINT: u64 = 2;
    pub const NOTIF: u64 = 3;
    pub const MEM: u64 = 4;
    pub const IRQ: u64 = 5;
    pub const PORTS: u64 = 6;
    pub const RESOURCE: u64 = 7;
    pub const REPLY: u64 = 8;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i64)]
pub enum Error {
    BadHandle = 1,
    /// The capability exists but lacks a required right.
    Denied = 2,
    /// Wrong object kind for this operation.
    WrongKind = 3,
    BadArg = 4,
    Fault = 5,
    NoMemory = 6,
    Quota = 7,
    TimedOut = 8,
    PeerClosed = 9,
    TooBig = 10,
    BadSyscall = 11,
    Exists = 12,
    NotFound = 13,
    Dead = 14,
    /// A reply or message could not be decoded.
    Protocol = 15,
    Io = 16,
}

impl Error {
    pub fn from_raw(v: i64) -> Error {
        use Error::*;
        const T: [Error; 16] = [
            BadHandle, Denied, WrongKind, BadArg, Fault, NoMemory, Quota, TimedOut, PeerClosed,
            TooBig, BadSyscall, Exists, NotFound, Dead, Protocol, Io,
        ];
        T.get((-v - 1) as usize).copied().unwrap_or(BadSyscall)
    }
}

pub type Result<T> = core::result::Result<T, Error>;

/// Maximum bytes in one IPC message; larger transfers share a memory object.
pub const MAX_MSG: usize = 64 * 1024;
pub const MAX_MSG_HANDLES: usize = 4;

/// What woke a `RECV`.
pub mod event {
    /// A client's `CALL`; answer it through the one-shot reply capability.
    pub const MESSAGE: u32 = 0;
    /// Bits arrived on the notification passed to `RECV`.
    pub const NOTIFY: u32 = 1;
    /// The last capability carrying this badge is gone: the client left.
    pub const CLOSED: u32 = 2;
}

/// IPC control block, read and written by the kernel at `CALL`/`RECV`/`REPLY`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct IpcBuf {
    pub tx_ptr: u64,
    pub rx_ptr: u64,
    pub tx_len: u32,
    pub rx_cap: u32,
    pub tx_n: u32,
    /// For `RECV`: answer this reply capability first (0 = none).
    pub reply_to: u32,
    pub tx_h: [u32; MAX_MSG_HANDLES],
    // --- written by the kernel ---
    pub kind: u32,
    pub rx_len: u32,
    pub rx_n: u32,
    pub reply: u32,
    pub badge: u64,
    pub bits: u64,
    pub rx_h: [u32; MAX_MSG_HANDLES],
}

pub const IPC_IN_BYTES: usize = 48;
pub const IPC_OUT_BYTES: usize = 48;

impl IpcBuf {
    pub fn parse_in(b: &[u8; IPC_IN_BYTES]) -> IpcBuf {
        let q = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        let d = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        IpcBuf {
            tx_ptr: q(0),
            rx_ptr: q(8),
            tx_len: d(16),
            rx_cap: d(20),
            tx_n: d(24),
            reply_to: d(28),
            tx_h: [d(32), d(36), d(40), d(44)],
            ..Default::default()
        }
    }
    pub fn emit_out(&self) -> [u8; IPC_OUT_BYTES] {
        let mut b = [0; IPC_OUT_BYTES];
        b[0..4].copy_from_slice(&self.kind.to_le_bytes());
        b[4..8].copy_from_slice(&self.rx_len.to_le_bytes());
        b[8..12].copy_from_slice(&self.rx_n.to_le_bytes());
        b[12..16].copy_from_slice(&self.reply.to_le_bytes());
        b[16..24].copy_from_slice(&self.badge.to_le_bytes());
        b[24..32].copy_from_slice(&self.bits.to_le_bytes());
        for (i, h) in self.rx_h.iter().enumerate() {
            b[32 + i * 4..36 + i * 4].copy_from_slice(&h.to_le_bytes());
        }
        b
    }
}

/// One record of `SYS_STAT(PROCS)`, 64 bytes, little endian.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProcStat {
    pub id: u32,
    pub prio: u32,
    pub pages: u64,
    pub handles: u32,
    pub threads: u32,
    pub cpu_ns: u64,
    pub name: [u8; 32],
}
impl ProcStat {
    pub const SIZE: usize = 64;
    pub fn to_bytes(&self) -> [u8; 64] {
        let mut b = [0; 64];
        b[0..4].copy_from_slice(&self.id.to_le_bytes());
        b[4..8].copy_from_slice(&self.prio.to_le_bytes());
        b[8..16].copy_from_slice(&self.pages.to_le_bytes());
        b[16..20].copy_from_slice(&self.handles.to_le_bytes());
        b[20..24].copy_from_slice(&self.threads.to_le_bytes());
        b[24..32].copy_from_slice(&self.cpu_ns.to_le_bytes());
        b[32..64].copy_from_slice(&self.name);
        b
    }
    pub fn from_bytes(b: &[u8]) -> Option<ProcStat> {
        let b = b.get(..64)?;
        let d = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let q = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        let mut name = [0; 32];
        name.copy_from_slice(&b[32..64]);
        Some(ProcStat { id: d(0), prio: d(4), pages: q(8), handles: d(16), threads: d(20), cpu_ns: q(24), name })
    }
    pub fn name(&self) -> &str {
        let n = self.name.iter().position(|&c| c == 0).unwrap_or(32);
        core::str::from_utf8(&self.name[..n]).unwrap_or("?")
    }
}

// ---------------------------------------------------------------------------
// Process start-up block: one read-only page at STARTUP_VA listing the named
// capabilities the parent chose to give this process, plus an argument string.
// ---------------------------------------------------------------------------

pub const STARTUP_VA: u64 = 0x7FFF_F000_0000;
pub const STACK_TOP: u64 = 0x7FFF_E000_0000;
pub const STACK_SIZE: u64 = 256 * 1024;
pub const STARTUP_MAGIC: u32 = 0x5452_5453;
pub const STARTUP_NAME: usize = 20;
pub const STARTUP_MAX_CAPS: usize = 64;
const ST_HDR: usize = 16;
const ST_ENT: usize = STARTUP_NAME + 4;

/// Serialise a start-up block. Returns the number of bytes used.
pub fn startup_write(out: &mut [u8], caps: &[(&str, u32)], args: &str) -> Result<usize> {
    let args_at = ST_HDR + caps.len() * ST_ENT;
    if caps.len() > STARTUP_MAX_CAPS || args_at + args.len() > out.len() {
        return Err(Error::TooBig);
    }
    out[0..4].copy_from_slice(&STARTUP_MAGIC.to_le_bytes());
    out[4..8].copy_from_slice(&(caps.len() as u32).to_le_bytes());
    out[8..12].copy_from_slice(&(args.len() as u32).to_le_bytes());
    for (i, (name, h)) in caps.iter().enumerate() {
        if name.len() > STARTUP_NAME {
            return Err(Error::TooBig);
        }
        let e = &mut out[ST_HDR + i * ST_ENT..ST_HDR + (i + 1) * ST_ENT];
        e.fill(0);
        e[..name.len()].copy_from_slice(name.as_bytes());
        e[STARTUP_NAME..].copy_from_slice(&h.to_le_bytes());
    }
    out[args_at..args_at + args.len()].copy_from_slice(args.as_bytes());
    Ok(args_at + args.len())
}

pub struct Startup<'a>(pub &'a [u8]);
impl<'a> Startup<'a> {
    fn word(&self, o: usize) -> usize {
        self.0.get(o..o + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
    }
    pub fn caps(&self) -> impl Iterator<Item = (&'a str, u32)> + '_ {
        (0..self.word(4).min(STARTUP_MAX_CAPS)).filter_map(move |i| {
            let e = self.0.get(ST_HDR + i * ST_ENT..ST_HDR + (i + 1) * ST_ENT)?;
            let n = e[..STARTUP_NAME].iter().position(|&c| c == 0).unwrap_or(STARTUP_NAME);
            let h = u32::from_le_bytes(e[STARTUP_NAME..].try_into().unwrap());
            Some((core::str::from_utf8(&e[..n]).ok()?, h))
        })
    }
    pub fn args(&self) -> &'a str {
        let at = ST_HDR + self.word(4).min(STARTUP_MAX_CAPS) * ST_ENT;
        self.0.get(at..at + self.word(8)).and_then(|b| core::str::from_utf8(b).ok()).unwrap_or("")
    }
}

// ---------------------------------------------------------------------------
// Boot hand-off
// ---------------------------------------------------------------------------

/// All physical memory is visible to the kernel at this offset.
pub const PHYSMAP: u64 = 0xFFFF_8000_0000_0000;
pub const KERNEL_BASE: u64 = 0xFFFF_FFFF_8000_0000;
/// Uncached windows prepared by the loader for the interrupt controllers.
pub const LAPIC_VA: u64 = 0xFFFF_FF00_0000_0000;
pub const IOAPIC_VA: u64 = 0xFFFF_FF00_0001_0000;
pub const KSTACK_TOP: u64 = 0xFFFF_FF80_0000_0000;
pub const KSTACK_SIZE: u64 = 128 * 1024;

pub const BOOT_MAGIC: u64 = 0x4F52_494F_4E5F_3031; // "ORION_01"
pub const MAX_REGIONS: usize = 256;
pub const MAX_CPUS: usize = 64;
pub const MAX_IOAPICS: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MemRegion {
    pub base: u64,
    pub len: u64,
    /// 1 = free RAM, 2 = RAM in use by the loader's output or firmware.
    pub kind: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FbInfo {
    pub base: u64,
    pub size: u64,
    pub width: u32,
    pub height: u32,
    /// Pixels per scan line.
    pub stride: u32,
    /// 0 = BGRX bytes, 1 = RGBX bytes.
    pub format: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct IoApic {
    pub addr: u32,
    pub gsi_base: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct IrqOverride {
    pub isa: u32,
    pub gsi: u32,
    /// Bit 0: active low, bit 1: level triggered, bit 31: entry valid.
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AcpiInfo {
    pub lapic: u64,
    pub ioapics: [IoApic; MAX_IOAPICS],
    pub overrides: [IrqOverride; 16],
    pub ecam_base: u64,
    pub ecam_bus_start: u32,
    pub ecam_bus_end: u32,
    pub pm1a_cnt: u32,
    pub pm1b_cnt: u32,
    /// `\_S5` sleep types, or `u32::MAX` when not found.
    pub s5a: u32,
    pub s5b: u32,
    /// Reset register: address space id (0 memory, 1 I/O), value, address.
    pub reset_space: u32,
    pub reset_value: u32,
    pub reset_addr: u64,
    /// Port and value that switch the platform into ACPI mode.
    pub smi_cmd: u32,
    pub acpi_enable: u32,
    pub n_cpus: u32,
    pub cpu_apic: [u32; MAX_CPUS],
}
impl Default for AcpiInfo {
    fn default() -> Self {
        AcpiInfo {
            lapic: 0xFEE0_0000,
            ioapics: [IoApic::default(); MAX_IOAPICS],
            overrides: [IrqOverride::default(); 16],
            ecam_base: 0,
            ecam_bus_start: 0,
            ecam_bus_end: 0,
            pm1a_cnt: 0,
            pm1b_cnt: 0,
            s5a: u32::MAX,
            s5b: u32::MAX,
            reset_space: u32::MAX,
            reset_value: 0,
            reset_addr: 0,
            smi_cmd: 0,
            acpi_enable: 0,
            n_cpus: 0,
            cpu_apic: [0; MAX_CPUS],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BootInfo {
    pub magic: u64,
    pub tsc_hz: u64,
    pub unix_secs: u64,
    pub bootfs: u64,
    pub bootfs_len: u64,
    /// `\ORION\ORION.CFG`, page aligned, may be empty.
    pub config: u64,
    pub config_len: u64,
    pub fb: FbInfo,
    pub acpi: AcpiInfo,
    pub seed: [u8; 32],
    pub n_regions: u64,
    pub regions: [MemRegion; MAX_REGIONS],
}
