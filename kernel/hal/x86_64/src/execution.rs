//! Initial address space construction while the user thread is suspended.
#![forbid(unsafe_code)]
use crate::{
    handoff::State,
    mmu::user::{Setup, User},
    traps::entry,
};
use quartz_abi::Error;
#[cfg(feature = "lab")]
use quartz_abi::Rights;
use quartz_core::{
    hal::{Access, PAGE_BYTES as PAGE},
    mem::{Budget, Cost, Pool},
    syscall::Platform,
};
type Checked<T> = core::result::Result<T, Error>;
type Trace = quartz_core::trace::Diagnostics<32>;
type Result<T> = core::result::Result<T, &'static str>;
#[cfg(feature = "lab")]
mod checks;
#[cfg(feature = "lab")]
use crate::serial;
#[cfg(feature = "lab")]
use checks::Evidence;
mod processes;
#[cfg(feature = "lab")]
mod qdbg;
#[cfg(feature = "lab")]
mod scale;
#[cfg(feature = "lab")]
use crate::handoff;
use crate::traps::{ring, xstate};
use quartz_core::sched::CpuQuota;
#[cfg(feature = "lab")]
use quartz_core::{sched::Switch, syscall::LAB};
#[cfg(feature = "lab")]
use quartz_core::{
    sched::{Band, Scheduler},
    syscall::CHILD,
};
#[cfg(feature = "lab")]
mod contexts;
mod schedule;
use quartz_abi::wire::Bootstrap;
#[cfg(feature = "lab")]
use quartz_abi::{CapId, Kind};
#[cfg(feature = "lab")]
use quartz_core::cap::References;
use quartz_core::syscall::{
    self, ARCHIVE, BOOT, Inventory, SCRATCH, STACK, STACK_BYTES, TLS, load_into,
};
pub(super) type Memory<'a, 'p> = syscall::Memory<'a, &'a mut User<'p>>;
type Caps<'a, 'p> = syscall::Caps<'a, &'a mut User<'p>>;
#[cfg(not(feature = "lab"))]
#[derive(Default)]
struct Evidence;
#[cfg(not(feature = "lab"))]
impl syscall::Observer<&mut User<'_>> for Evidence {}
type Managed<'a, 'p> = syscall::Child<'a, &'a mut User<'p>, Evidence>;
#[cfg(feature = "lab")]
fn bootstrap<'a, 'p>(
    caps: &mut Caps<'a, 'p>,
    b: &'a Budget<'a>,
    archive: &[u8],
    task: &mut Managed<'a, 'p>,
    frame: &mut ring::Frame,
) -> Checked<Bootstrap> {
    let files = quartz_boot::archive::Archive::parse(archive).map_err(|_| Error::Invalid)?;
    let root = quartz_core::hal::Space(3);
    caps.store_mut().vm.platform().switch(root)?;
    frame.rdx = if handoff::fault() == 35 {
        6
    } else if handoff::fault() == 34 {
        5
    } else {
        u64::from(handoff::stage().saturating_sub(6))
    };
    let budget = caps.store_mut().budget.insert(b, b)?;
    let space = caps.store_mut().space.insert(b, root)?;
    let mut boot = Bootstrap::new();
    boot.archive_base = ARCHIVE;
    boot.archive_size = archive.len() as u64;
    for (id, rights) in [(budget, Rights::MANAGE), (space, Rights::MAP)] {
        let cap = match caps.grant(0, b, id, rights) {
            Err(Error::Quota) if boot.count == 1 && b.used().slots == 1 => {
                return Err(Error::Cancelled);
            }
            other => other?,
        };
        caps.store_mut().release(id);
        boot.handles[boot.count as usize] = cap.raw();
        boot.count += 1;
    }
    if handoff::stage() >= 6 {
        boot.ipc_page = TLS + PAGE;
        load_into(
            &mut caps.store_mut().vm,
            b,
            root,
            boot.ipc_page,
            PAGE,
            &[],
            Access::ReadWrite,
        )?;
        #[cfg(feature = "lab-log")]
        {
            let id = caps.store_mut().debug.insert(b, None)?;
            boot.handles[2] = caps.grant(0, b, id, Rights::WRITE)?.raw();
            caps.store_mut().release(id);
            boot.count += 1;
        }
    }
    #[cfg(feature = "lab")]
    if handoff::fault() == 18 {
        // Synthetic Ring 3 program. Read the typed SELF_WAIT handle from
        // bootstrap +32, attempt stop and device control, then exit 42.
        let sample = [
            // Clear TLS and argument before the single-word TaskStop.
            0x31, 0xf6, 0x31, 0xd2, 0x48, 0x8b, 0x5f, 0x20, 0x48, 0x89, 0xdf, 0xb8, 27, 0, 0, 0,
            0x0f, 0x05, 0x48, 0x89, 0xdf, 0xb8, 30, 0, 0, 0, 0x0f, 0x05, 0xbf, 42, 0, 0, 0, 0xb8,
            19, 0, 0, 0, 0x0f, 0x05, 0x0f, 0x0b,
        ];
        frame.rdx = 4;
        boot.handles[boot.count as usize] =
            syscall::boot_segment(caps, b, root, &sample, PAGE, true)?.raw();
        boot.count += 1;
    }
    let packaged =
        (handoff::stage() >= 7 || matches!(handoff::fault(), 54..=56)) && handoff::fault() != 18;
    if packaged {
        let package = orion_elf::package::decode(files.get("child").ok_or(Error::Invalid)?)?;
        let mut handles = [0; 3];
        for (i, row) in package.rows.iter().enumerate() {
            handles[i] =
                syscall::boot_segment(caps, b, root, row.data, row.pages() * PAGE, i == 0)?.raw();
            boot.handles[boot.count as usize] = handles[i];
            boot.count += 1;
        }
        task.bind_manifest(package.manifest(handles));
    }
    if handoff::stage() >= 7 || packaged {
        let manager = caps.store_mut().processes.insert(b, true)?;
        boot.handles[boot.count as usize] = caps.grant(0, b, manager, Rights::MANAGE)?.raw();
        caps.store_mut().release(manager);
        boot.count += 1;
    }
    let expected = [
        Some((Kind::Budget, Rights::MANAGE)),
        Some((Kind::AddressSpace, Rights::MAP)),
        #[cfg(feature = "lab-log")]
        (handoff::stage() >= 6).then_some((Kind::Debug, Rights::WRITE)),
        #[cfg(feature = "lab")]
        (packaged || handoff::fault() == 18)
            .then_some((Kind::Vmo, Rights::READ | Rights::MAP | Rights::EXECUTE)),
        packaged.then_some((Kind::Vmo, Rights::READ | Rights::MAP)),
        packaged.then_some((Kind::Vmo, Rights::READ | Rights::MAP)),
        (handoff::stage() >= 7 || packaged).then_some((Kind::Process, Rights::MANAGE)),
    ];
    let grants = expected.into_iter().flatten();
    if grants.clone().count() != boot.count as usize {
        return Err(Error::Denied);
    }
    for (raw, expected) in boot.handles.iter().zip(grants) {
        let cap = caps.inspect(0, CapId::try_from(*raw)?)?;
        if (cap.object.kind(), cap.rights) != expected || cap.badge.is_some() {
            return Err(Error::Denied);
        }
    }
    if b.used().slots != boot.count
        || caps
            .lookup(
                0,
                CapId::try_from(boot.handles[1])?,
                Kind::AddressSpace,
                Rights::MAP,
            )?
            .object
            != space
    {
        return Err(Error::Denied);
    }
    Ok(boot)
}
fn reply(f: &mut ring::Frame, status: u64, words: [u64; 4]) {
    f.rax = status;
    [f.rdi, f.rsi, f.rdx, f.r10] = words;
    f.r8 = 0;
    f.r9 = 0;
}
pub(crate) const BSP_SLOTS: usize = 32;
const INIT_SLOTS: u64 = 128;
fn boot_budget(slots: u64) -> Result<Budget<'static>> {
    Budget::new(
        Cost {
            pages: 96,
            // Two dispatcher slots plus the child lifecycle reservation.
            threads: 3,
            objects: 32,
            tables: 384,
            slots,
            pinned: 4,
            queued: 16,
        },
        Cost::default(),
    )
    .map_err(|_| "load budget")
}
pub(super) fn boot(setup: &mut Setup, pool: &Pool<'static>, state: &State) -> Result<()> {
    let bytes = state.archive;
    #[cfg(feature = "lab")]
    {
        let baseline = pool.remaining();
        if matches!(handoff::fault(), 19..=22 | 24..=26) {
            let b = boot_budget(INIT_SLOTS)?;
            {
                let mut user = setup.bind(pool, &b).map_err(|_| "context tables")?;
                contexts::prove(&mut user, pool, &b).map_err(|_| "context isolation")?;
            }
            if b.used() != Cost::default() || pool.remaining() != baseline {
                return Err("context leak");
            }
        }
        if handoff::fault() == 23 {
            let b = boot_budget(INIT_SLOTS)?;
            {
                let mut user = setup.bind(pool, &b).map_err(|_| "scheduler tables")?;
                schedule::prove(&mut user, pool, &b)
                    .inspect_err(|e| serial::line(format_args!("[QZ:SCHED-ERR] {e:?}")))
                    .map_err(|_| "preemption")?;
            }
            if b.used() != Cost::default() || pool.remaining() != baseline {
                return Err("scheduler leak");
            }
        }
        if matches!(handoff::fault(), 40..=53) {
            processes::start(setup, pool, bytes)
                .inspect_err(|e| serial::line(format_args!("[QZ:IPC-ERR] {e:?}")))
                .map_err(|_| "ipc")?;
        }
        if matches!(handoff::fault(), 37..=39) {
            processes::start(setup, pool, bytes)
                .inspect_err(|e| serial::line(format_args!("[QZ:EVENT-ERR] {e:?}")))
                .map_err(|_| "events")?;
            serial::line(format_args!(
                "[QZ:EVENT] clock ro batch revoke peer-gone timeout idle recovered pending stale expired"
            ));
        }
        if handoff::fault() == 34 {
            processes::start(setup, pool, bytes).map_err(|_| "group progress")?;
        }
        if handoff::fault() == 33 {
            processes::start(setup, pool, bytes)
                .inspect_err(|e| serial::line(format_args!("[QZ:THREAD-ERR] {e:?}")))
                .map_err(|_| "thread contexts")?;
            serial::line(format_args!(
                "[QZ:THREADS] shared-root tls registers preempt guard reused reclaimed"
            ));
        }
        if handoff::fault() == 36 {
            scale::prove(setup, pool)
                .inspect_err(|e| serial::line(format_args!("[QZ:SCALE-ERR] {e:?}")))
                .map_err(|_| "metadata scale")?;
        }
        if handoff::fault() == 31 {
            processes::prove(setup, pool, bytes)?;
        }
        let failures = if handoff::stage() >= 5 { 5 } else { 0 };
        for case in 0..=failures + 1 {
            let slots = if case == 0 { 1 } else { INIT_SLOTS };
            let corrupt = (1..=failures).contains(&case).then(|| case - 1);
            let result =
                processes::group(setup, pool, bytes, processes::Profile::Init, slots, corrupt);
            if slots == 1 || corrupt.is_some() {
                // Fail at grant two or terminate a live task before returning from syscall one.
                if result != Err(Error::Cancelled) {
                    return Err("load fault injection");
                }
            } else {
                result
                    .inspect_err(|e| serial::line(format_args!("[QZ:LOAD-ERR] {e:?}")))
                    .map_err(|_| "init load")?;
            }
            if pool.remaining() != baseline {
                return Err("load leak");
            }
        }
        // Every group has released its task records, mappings and budgets.
        if handoff::fault() == 56 {
            serial::line(format_args!(
                "[QZ:IPC] readonly revoked peer-gone reconnected reclaimed"
            ));
        }
        serial::line(format_args!(
            "[QZ:INIT] bss stack tls bootstrap grants rollback"
        ));
        if handoff::stage() >= 5 {
            serial::line(format_args!(
                "[QZ:RING3] cpl3 syscall resumed invalid-return stopped"
            ));
        }
        if handoff::stage() >= 6 {
            #[cfg(not(feature = "lab-log"))]
            serial::line(format_args!("[QZ:LOG] disabled"));
            serial::line(format_args!("[QZ:ABI] caps vmo invalid denied unsupported"));
        }
        if handoff::stage() >= 7 {
            serial::line(format_args!(
                "[QZ:CHILD] private-root explicit-grant started once"
            ));
        }
        if handoff::stage() >= 8 {
            serial::line(format_args!(
                "[QZ:EXIT] normal stopped guard stale-reply reclaimed"
            ));
        }
        if handoff::stage() == 9 {
            if handoff::fault() == 32 {
                serial::line(format_args!("[QZ:PROCLOAD] sealed private-data retired=16"));
            }
            serial::line(format_args!("[QZ:USER]"));
        }
        Ok(())
    }
    #[cfg(not(feature = "lab"))]
    {
        processes::start(setup, pool, bytes).map_err(|_| "init load")?;
        crate::serial::line(format_args!("[QZ:INIT] restricted exit=0"));
        Ok(())
    }
}
