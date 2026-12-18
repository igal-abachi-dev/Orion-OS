//! Capability and kernel-object management.
//!
//! This is the heart of the security model. All resources are
//! reached only through capabilities stored in CNodes.

use nova_abi::CapType;

/// Opaque capability pointer used by userspace (index into a CNode).
pub type CPtr = u64;

/// Rights mask (see nova_abi::rights).
pub type Rights = u8;

/// A capability slot entry (simplified).
#[derive(Debug, Clone, Copy)]
pub struct Cap {
    pub ty: CapType,
    pub rights: Rights,
    /// Kernel-internal object pointer / badge (implementation detail).
    pub object: u64,
}

impl Cap {
    pub const NULL: Cap = Cap {
        ty: CapType::Null,
        rights: 0,
        object: 0,
    };

    pub fn is_null(&self) -> bool {
        self.ty == CapType::Null
    }
}

/// Bootstrap the root CNode and return a handle to the initial root task.
///
/// In the real implementation this will:
/// 1. Allocate an Untyped from the physical memory allocator.
/// 2. Retype it into a CNode large enough for the root task.
/// 3. Mint initial capabilities (framebuffer, IRQ control, etc.).
/// 4. Create a TCB and bind the CNode + VSpace to it.
pub fn bootstrap_root() -> RootTask {
    // Skeleton: return a dummy.
    RootTask { _private: () }
}

/// Handle representing the first userspace task.
pub struct RootTask {
    _private: (),
}
