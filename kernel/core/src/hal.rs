//! Platform operations use typed identifiers, never pointers into guest memory.
use quartz_abi::Error;
pub const PAGE_BYTES: u64 = 4096;

macro_rules! aligned_address {
    ($ty:ident) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub struct $ty(u64);
        impl $ty {
            pub const fn from_address(addr: u64) -> Result<Self, Error> {
                if addr.is_multiple_of(PAGE_BYTES) {
                    Ok(Self(addr))
                } else {
                    Err(Error::Invalid)
                }
            }
            pub const fn address(self) -> u64 {
                self.0
            }
            pub const fn index(self) -> u64 {
                self.0 / PAGE_BYTES
            }
        }
    };
}
aligned_address!(Frame);
aligned_address!(Page);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Space(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    ReadWrite,
    ReadExecute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mapping {
    pub frame: Frame,
    pub access: Access,
    pub user: bool,
}

/// Implementations must independently check that the frame is owned RAM.
pub trait Frames {
    /// No new owner may observe a frame until zeroing succeeds.
    fn zero(&mut self, frame: Frame) -> Result<(), Error>;
}

pub trait Translation {
    /// Fallback for platforms without a frame-backed table allocator.
    /// A platform billing actual growth must verify the owner before
    /// waiving this per-region reservation.
    fn table_reservation(
        &self,
        _budget: &crate::mem::Budget<'_>,
        base: u64,
        bytes: u64,
    ) -> Result<u64, Error> {
        crate::mem::table_pages(base, bytes)
    }

    /// Atomically compare the current translation with old, replace it with
    /// new and finish invalidation before returning. On failure both the
    /// translation and the allocation ledger must be unchanged.
    /// With exclusive ownership and no intervening operations, reverting
    /// successful replacements in reverse order must always succeed. Removing
    /// a known live translation during teardown must not require allocation.
    fn replace(
        &mut self,
        space: Space,
        page: Page,
        old: Option<Mapping>,
        new: Option<Mapping>,
    ) -> Result<(), Error>;
}

/// Irreversible removal under exclusive ownership of a live translation.
/// No allocation, retry or rollback. Return only after all relevant TLBs
/// acknowledge invalidation. A ledger mismatch is a kernel invariant failure.
pub trait RevokeTranslation: Translation {
    /// Called with the branch marked, before any CPU mapping or backing
    /// reference can be released. The default is for machines without
    /// assigned devices. DMA adapters must synchronously quiesce matching
    /// leases or pin them in quarantine until device and IOTLB fences finish.
    fn fence_dma(&mut self, _branch: crate::cap::Branch<'_>) {}
    /// Return a detached, empty private root. Fixed-root adapters refuse.
    fn release_root(&mut self, _space: Space) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    fn invalidate_live(&mut self, space: Space, page: Page, expected: Mapping);
}

pub trait Interrupts {
    type Saved;
    fn mask(&mut self) -> Self::Saved;
    /// Restore only the immediately enclosing mask on this CPU.
    fn restore(&mut self, saved: Self::Saved);
}
pub trait Clock {
    /// Monotonic nanoseconds since boot, independent of wall time.
    fn ticks(&self) -> u64;
}

/// Only the kernel half is a Rust slice. The user half stays an integer.
pub enum Buffer<'a> {
    FromUser(&'a mut [u8]),
    ToUser(&'a [u8]),
}
pub trait UserAccess: Translation {
    /// Check the active root, every U/S bit, frame and effective protection.
    fn verify(&self, space: Space, page: Page, expected: Mapping) -> Result<(), Error>;
    /// The caller holds the translation lock. The HAL must independently
    /// reject invalid addresses and restore access controls before returning.
    fn transfer(&mut self, space: Space, address: u64, buffer: Buffer<'_>) -> Result<(), Error>;
}
