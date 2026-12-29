//! Quartz ABI v0. Fixed-width little-endian words. Only integers cross
//! the privilege boundary. See docs/decisions/abi-v0.md.
#![no_std]
#![forbid(unsafe_code)]

macro_rules! registry{
    ($name:ident, $unknown:ident, $($tag:ident=$value:literal),+ $(,)?)=>{
        #[derive(Debug,Clone,Copy,PartialEq,Eq)]
        #[repr(u64)]
        pub enum $name{$($tag=$value,)+}
        impl TryFrom<u64> for $name {
            type Error=Error;
            fn try_from(raw:u64)->Result<Self,Error>{
                match raw{$($value=>Ok(Self::$tag),)+_=>Err(Error::$unknown)}
            }
        }
    }
}
registry!(
    Error,
    Invalid,
    Denied = 1,
    Stale = 2,
    Invalid = 3,
    Busy = 4,
    Quota = 5,
    Timeout = 6,
    Cancelled = 7,
    PeerGone = 8,
    Unsupported = 9,
    NotReady = 16
);
registry!(
    Syscall,
    Unsupported,
    CapDerive = 0,
    CapGrant = 1,
    CapClose = 2,
    CapRevoke = 3,
    EndpointCreate = 4,
    IpcCall = 5,
    IpcRecv = 6,
    IpcReply = 7,
    IpcReplyRecv = 81,
    EventCreate = 8,
    EventSignal = 9,
    EventWait = 10,
    VmoCreate = 11,
    VmoClone = 12,
    VmMap = 13,
    VmUnmap = 14,
    VmProtect = 15,
    ProcCreate = 16,
    ThreadCreate = 17,
    ThreadStart = 18,
    ThreadExit = 19,
    FutexWait = 20,
    FutexWake = 21,
    IrqBind = 22,
    IrqAck = 23,
    IommuMap = 24,
    DebugLog = 25,
    IommuUnmap = 26,
    TaskStop = 27,
    TaskWait = 28,
    ClockRead = 29,
    DeviceControl = 30,
    FaultReply = 31,
    VmoSeal = 64,
    ProcCreateEmpty = 82,
    ProcLoad = 83,
    WaitMany = 70,
    WaitSetCreate = 85,
    WaitSetControl = 86,
    ThreadYield = 87,
    ObjectQuery = 84
);
pub mod ipc;
pub mod launch;

// Numbers only. Keep these out of Syscall and dispatch until the
// operation, authority contract and version negotiation pass review.
registry!(
    ReservedSyscall,
    Unsupported,
    BudgetCreate = 65,
    BudgetQuery = 66,
    AddressSpaceCreate = 67,
    ThreadSetPriority = 68,
    CpuQuotaSet = 69,
    VmoResize = 71,
    VmoDecommit = 72,
    ThreadSuspend = 73,
    ThreadReadRegisters = 74,
    IpcSend = 75,
    VcpuCreate = 76,
    VcpuRun = 77,
    VcpuReadState = 78,
    VcpuWriteState = 79,
    VcpuInjectInterrupt = 80,
    PagerCreate = 88,
    VmoCreatePaged = 89,
    PagerSupply = 90,
    VmoRestrict = 91
);

/// No global syscall flags are assigned in v0. Operation-specific arguments
/// are decoded by each handler. An absent handler has no side effects.
pub fn dispatch<T>(
    op: u64,
    flags: u64,
    handler: impl FnOnce(Syscall) -> Option<Result<T, Error>>,
) -> Result<T, Error> {
    if flags != 0 {
        return Err(Error::Invalid);
    }
    // Reserved tombstone. Preserve the original discriminant for diagnostics.
    if op == Syscall::ProcCreate as u64 {
        return Err(Error::Unsupported);
    }
    handler(op.try_into()?).unwrap_or(Err(Error::Unsupported))
}

/// Internal classification, never serialized as a Rust discriminant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Vmo,
    AddressSpace,
    Endpoint,
    Reply,
    Event,
    WaitSet,
    Process,
    Thread,
    Budget,
    Irq,
    Device,
    Dma,
    Debug,
    Clock,
    CodeFactory,
}
impl Kind {
    /// Stable ObjectQuery codes. Independent of compiler layout.
    pub const fn wire(self) -> u64 {
        match self {
            Self::Vmo => 1,
            Self::AddressSpace => 2,
            Self::Endpoint => 3,
            Self::Reply => 4,
            Self::Event => 5,
            Self::WaitSet => 6,
            Self::Process => 7,
            Self::Thread => 8,
            Self::Budget => 9,
            Self::Irq => 10,
            Self::Device => 11,
            Self::Dma => 12,
            Self::Debug => 13,
            Self::Clock => 14,
            Self::CodeFactory => 15,
        }
    }
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rights(u64);
impl core::ops::BitOr for Rights {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}
impl Rights {
    pub const NONE: Self = Self(0);
    pub const READ: Self = Self(1);
    pub const WRITE: Self = Self(1 << 1);
    pub const EXECUTE: Self = Self(1 << 2);
    pub const MAP: Self = Self(1 << 3);
    pub const DERIVE: Self = Self(1 << 4);
    pub const GRANT: Self = Self(1 << 5);
    pub const REVOKE: Self = Self(1 << 6);
    pub const CALL: Self = Self(1 << 7);
    pub const RECEIVE: Self = Self(1 << 8);
    pub const SIGNAL: Self = Self(1 << 9);
    pub const WAIT: Self = Self(1 << 10);
    pub const MANAGE: Self = Self(1 << 11);
    pub const INSPECT: Self = Self(1 << 12);
    pub const fn bits(self) -> u64 {
        self.0
    }

    pub fn decode(kind: Kind, bits: u64) -> Result<Self, Error> {
        let valid = if kind == Kind::Debug { 0x1fff } else { 0xfff };
        if bits & !valid != 0 {
            return Err(Error::Invalid);
        }
        let lineage = Self::DERIVE | Self::GRANT | Self::REVOKE;
        let mask = match kind {
            Kind::Reply => Self::CALL,
            Kind::CodeFactory => Self::MANAGE,
            Kind::Vmo => {
                lineage | Self::READ | Self::WRITE | Self::EXECUTE | Self::MAP | Self::MANAGE
            }
            Kind::AddressSpace => lineage | Self::MAP | Self::MANAGE,
            Kind::Endpoint => lineage | Self::CALL | Self::RECEIVE | Self::MANAGE,
            Kind::WaitSet => Self::MANAGE | Self::WAIT,
            Kind::Event => lineage | Self::SIGNAL | Self::WAIT,
            Kind::Thread | Kind::Process => lineage | Self::MANAGE | Self::WAIT,
            Kind::Budget | Kind::Irq => lineage | Self::MANAGE,
            Kind::Device | Kind::Dma => {
                lineage | Self::READ | Self::WRITE | Self::MAP | Self::MANAGE
            }
            Kind::Debug if bits & Self::INSPECT.bits() != 0 => {
                Self::INSPECT | Self::DERIVE | Self::REVOKE
            }
            Kind::Debug => lineage | Self::WRITE,
            Kind::Clock => lineage | Self::READ,
        };
        mask.require(Self(bits))?;
        Ok(Self(bits))
    }
    pub fn require(self, needed: Self) -> Result<(), Error> {
        if needed.0 & !self.0 != 0 {
            Err(Error::Denied)
        } else {
            Ok(())
        }
    }
    pub fn derive(self, kind: Kind, child: Self) -> Result<Self, Error> {
        Self::decode(kind, self.0)?;
        self.require(Self::DERIVE | child)?;
        Ok(child)
    }
}
/// Caller-local slot (low 32 bits) and nonzero generation (high 32).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct CapId(u64);
impl CapId {
    pub const fn new(slot: u32, generation: u32) -> Result<Self, Error> {
        if generation == 0 {
            return Err(Error::Invalid);
        }
        Ok(Self((generation as u64) << 32 | slot as u64))
    }
    pub const fn raw(self) -> u64 {
        self.0
    }
    pub const fn slot(self) -> u32 {
        self.0 as u32
    }
    pub const fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }
}
impl TryFrom<u64> for CapId {
    type Error = Error;
    fn try_from(v: u64) -> Result<Self, Error> {
        Self::new(v as u32, (v >> 32) as u32)
    }
}
pub mod wire;

/// TaskWait output words are reason, fault address, error and reply handle.
/// Exit codes occupy the low 32 bits. Faults add the exception vector.
pub mod task {
    /// User-managed extents. The upper bound excludes runtime stacks.
    pub const MAP_START: u64 = 0x0300_0000;
    pub const MAP_END: u64 = 0x4000_0000;
    pub const STOPPED: u64 = 1 << 32;
    pub const FAULT: u64 = 2 << 32;
    pub const SUPERVISE: u64 = 1;
    /// Negotiated explicit stack top and TLS base in words five and six.
    pub const PRIVATE_CONTEXT: u64 = 1 << 32;
    pub const TERMINATE: u64 = 0;

    /// Secondary x86 boot-profile contexts. Each slot owns 16 stack
    /// pages, an unmapped page on either side, TLS and a runtime heap page.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ThreadLayout(u64);
    impl ThreadLayout {
        pub fn worker(index: u64) -> Result<Self, super::Error> {
            if (1..=7).contains(&index) {
                Ok(Self(index))
            } else {
                Err(super::Error::Invalid)
            }
        }
        pub fn stack(self) -> u64 {
            0x7000_0000 - self.0 * 0x20000
        }
        pub fn tls(self) -> u64 {
            0x900000 + self.0 * 0x4000
        }
        pub fn decode(stack: u64, tls: u64) -> Result<Self, super::Error> {
            let pair = Self::from_tls(tls)?;
            if stack != pair.stack() {
                return Err(super::Error::Invalid);
            }
            Ok(pair)
        }
        pub fn from_tls(tls: u64) -> Result<Self, super::Error> {
            let pair =
                Self::worker(tls.checked_sub(0x900000).ok_or(super::Error::Invalid)? / 0x4000)?;
            if tls != pair.tls() {
                return Err(super::Error::Invalid);
            }
            Ok(pair)
        }
    }
}

pub mod time {
    pub const PAGE: u64 = 0x803000;
    pub fn after(previous: u64, read: impl FnMut(usize) -> u64) -> Option<u64> {
        sample(read).filter(|&t| t > previous)
    }
    /// Read sequence, timestamp, sequence. A closure supplies ordered loads.
    pub fn sample(mut read: impl FnMut(usize) -> u64) -> Option<u64> {
        for _ in 0..3 {
            let before = read(0);
            if before == 0 || before & 1 != 0 {
                continue;
            }
            let ns = read(1);
            if read(0) == before {
                return Some(ns);
            }
        }
        None
    }
}
