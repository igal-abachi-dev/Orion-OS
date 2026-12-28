//! Private per-thread state. Standard XSAVE only, no lazy owner or
//! user-supplied restore image. Kernel code uses the soft-float target.
use super::ring;
use core::arch::{asm, x86_64::__cpuid_count};
use quartz_abi::Error;
use quartz_boot::xstate::Layout;
use quartz_core::{mem::Charge, syscall::TLS};

#[cfg(feature = "lab")]
pub(crate) static QUERIES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

fn query(leaf: u32, sub: u32) -> core::arch::x86_64::CpuidResult {
    #[cfg(feature = "lab")]
    QUERIES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    __cpuid_count(leaf, sub)
}

/// Owned by the executing CPU's setup. A resumed CPU must reinstall its
/// controls before binding a VM. This token cannot move between CPUs.
pub(crate) struct Cpu {
    layout: Option<Layout>,
    _local: core::marker::PhantomData<*mut ()>,
}

fn profile() -> Option<Layout> {
    Layout::detect(|leaf, sub| {
        let c = query(leaf, sub);
        [c.eax, c.ebx, c.ecx, c.edx]
    })
}

/// # Safety
/// Called once on the masked boot CPU, with CR0.TS and MP already set.
pub(super) unsafe fn install() -> Result<Cpu, Error> {
    let cpu = Cpu {
        layout: profile(),
        _local: core::marker::PhantomData,
    };
    let Some(layout) = cpu.layout else {
        return Ok(cpu);
    };
    // SAFETY: XSAVE and FXSAVE enumerated. Enable OSXSAVE, OSFXSR and
    // OSXMMEXCPT. Native x87 faults, no emulation. Retain TS until restore.
    unsafe {
        asm!("mov rax,cr0","and rax,-5","or rax,32","mov cr0,rax",
            "mov rax,cr4","or rax,0x40600","mov cr4,rax",out("rax")_, options(nostack));
        asm!("xsetbv",in("ecx")0u32,in("edx")0u32,in("eax")layout.mask(),options(nostack));
    }
    if query(1, 0).ecx & (1 << 27) == 0 {
        return Err(Error::Unsupported);
    }
    let active = profile().ok_or(Error::Unsupported)?;
    if !layout.compatible(active, xcr0(), query(13, 0).ebx) {
        return Err(Error::Denied);
    }
    Ok(cpu)
}

fn xcr0() -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: OSXSAVE is live on this CPU and XCR0 is architectural.
    unsafe {
        asm!("xgetbv",in("ecx")0u32,out("eax")lo,out("edx")hi,options(nostack));
    }
    u64::from(lo) | (u64::from(hi) << 32)
}

#[repr(align(64))]
struct Area([u8; 832]);
pub(crate) struct State<'a> {
    area: Area,
    layout: Option<Layout>,
    selectors: [u16; 4],
    fs: u64,
    tls: u64,
    _charge: Option<Charge<'a>>,
}
impl<'a> State<'a> {
    // Standalone lab probes do not occupy a charged registry slot.
    #[cfg(feature = "lab")]
    pub(crate) fn new(b: &'a quartz_core::mem::Budget<'a>, cpu: &Cpu) -> Result<Self, Error> {
        let mut s = Self::packed(cpu);
        s._charge = Some(b.charge(quartz_core::mem::Cost {
            tables: 1,
            ..Default::default()
        })?);
        Ok(s)
    }
    // Temporary on the BSP stack until the registry precharges its
    // aligned context slab. Never charge the same area a second time.
    pub(crate) fn packed(cpu: &Cpu) -> Self {
        let mut s = Self {
            area: Area([0; 832]),
            layout: cpu.layout,
            selectors: [0; 4],
            fs: TLS,
            tls: TLS,
            _charge: None,
        };
        s.reset();
        s
    }
    pub(crate) fn worker(cpu: &Cpu, layout: quartz_abi::task::ThreadLayout) -> Self {
        let mut state = Self::packed(cpu);
        state.tls = layout.tls();
        state.fs = state.tls;
        state
    }
    pub(crate) fn reset(&mut self) {
        self.selectors = [0; 4];
        self.fs = self.tls;
        self.area.0.fill(0);
        self.area.0[..2].copy_from_slice(&0x37fu16.to_le_bytes());
        self.area.0[24..28].copy_from_slice(&0x1f80u32.to_le_bytes());
        if let Some(layout) = self.layout {
            // Explicitly load all physical x87 slots and both vector halves.
            self.area.0[512..516].copy_from_slice(&layout.mask().to_le_bytes());
        }
    }
    #[cfg(feature = "lab")]
    pub(crate) fn trap_vectors(&mut self) {
        self.layout = None;
    }

    /// # Safety
    /// Same contract as Frame::enter. The BSP stays masked across this
    /// transition. No foreign image can enter this private slot.
    pub(super) unsafe fn enter(
        &mut self,
        f: &mut ring::Frame,
        cpu: &Cpu,
        cr4: u64,
    ) -> Result<(), Error> {
        if self
            .layout
            .is_some_and(|layout| !layout.can_restore(cpu.layout, cr4, xcr0))
        {
            return Err(Error::Denied);
        }
        // SAFETY: Only fixed GDT data/readable code or null selectors
        // previously accepted at CPL3. No LDT, WRFSBASE or WRGSBASE.
        // Reinstall the private kernel GS anchor after loading selectors.
        unsafe {
            ring::segments(self.selectors, self.fs);
        }
        if let Some(layout) = self.layout {
            let image = &self.area.0[..layout.bytes()];
            // SAFETY: Standard private image from XSAVE64 on a compatible
            // CPU or initialized above. FNINIT clears stale x87 pointers.
            unsafe {
                asm!("clts","fninit","xrstor64 [{}]",in(reg)image.as_ptr(),
                in("eax")layout.mask(),in("edx")0u32,options(nostack));
            }
        }
        // SAFETY: Checked by the exclusive entry wrapper. The continuation
        // cannot switch roots before all state has been captured below.
        let result = unsafe { f.enter() };
        if let Some(layout) = self.layout {
            let image = &mut self.area.0[..layout.bytes()];
            // SAFETY: Same CPU, mask and aligned image. Standard XSAVE writes
            // all requested state. Re-arm TS before any scheduler work.
            unsafe {
                asm!("xsave64 [{}]","mov rax,cr0","or rax,8","mov cr0,rax",
                in(reg)image.as_mut_ptr(),inout("eax")layout.mask()=>_,in("edx")0u32,options(nostack));
            }
        }
        let (ds, es, fs, gs): (u16, u16, u16, u16);
        let (lo, hi): (u32, u32);
        // SAFETY: Read the saved user selectors and architectural FS base.
        // The syscall and trap stubs have already switched to kernel GS.
        unsafe {
            asm!("mov {0:x},ds","mov {1:x},es","mov {2:x},fs","mov {3:x},gs","rdmsr",
                out(reg)ds,out(reg)es,out(reg)fs,out(reg)gs,in("ecx")0xc0000100u32,
                out("eax")lo,out("edx")hi,options(nostack));
        }
        self.selectors = [ds, es, fs, gs];
        self.fs = u64::from(lo) | (u64::from(hi) << 32);
        if (self.fs != 0 && self.fs != self.tls)
            || !self
                .selectors
                .iter()
                .all(|&s| matches!(s,0..=3|0x28..=0x33) && s & 4 == 0)
        {
            return Err(Error::Denied);
        }
        result
    }
}
