//! User ABI v0 veneers. Syscall inputs are never kernel pointers.
#[cfg(feature = "lab")]
use super::Bootstrap;
use super::{CallError, abort};
#[cfg(feature = "lab")]
use quartz_abi::Error;
use quartz_abi::{Rights as R, Syscall as Op};
type Reply = Result<u64, CallError>;
pub fn exit(code: u64) -> ! {
    let _ = call(Op::ThreadExit as u64, [code, 0, 0, 0, 0, 0]);
    abort()
}
pub fn device_check(handle: u64) -> Reply {
    call(Op::DeviceControl as u64, [handle, 0, 0, 0, 0, 0])
}
pub fn thread(process: u64, entry: u64, mode: u64, supervision: u64) -> Reply {
    call(
        Op::ThreadCreate as u64,
        [process, entry, mode, supervision, 0, 0],
    )
}
pub fn yield_now() -> Reply {
    call(Op::ThreadYield as u64, [0; 6])
}
pub fn thread_with_context(
    process: u64,
    entry: u64,
    argument: u64,
    supervise: bool,
    stack: u64,
    tls: u64,
) -> Reply {
    call(
        Op::ThreadCreate as u64,
        [
            process,
            entry,
            argument,
            quartz_abi::task::PRIVATE_CONTEXT | u64::from(supervise),
            stack,
            tls,
        ],
    )
}
pub fn start(thread: u64) -> Reply {
    call(Op::ThreadStart as u64, [thread, 0, 0, 0, 0, 0])
}
fn call(op: u64, args: [u64; 6]) -> Reply {
    words(op, args).map(|v| v[0])
}
pub fn wait(task: u64) -> Result<[u64; 4], CallError> {
    words(Op::TaskWait as u64, [task, 0, 0, 0, 0, 0])
}
pub fn stop(task: u64) -> Reply {
    call(Op::TaskStop as u64, [task, 0, 0, 0, 0, 0])
}
pub fn terminate(reply: u64) -> Reply {
    call(
        Op::FaultReply as u64,
        [reply, quartz_abi::task::TERMINATE, 0, 0, 0, 0],
    )
}
fn words(op: u64, args: [u64; 6]) -> Result<[u64; 4], CallError> {
    let [a, b, c, d, _, _] = six(op, args)?;
    Ok([a, b, c, d])
}
fn six(
    op: u64,
    [mut a, mut b, mut c, mut d, mut e, mut f]: [u64; 6],
) -> Result<[u64; 6], CallError> {
    let status: u64;
    // SAFETY: VM veneers only map the reserved arena. IPC validates mode and
    // exclusively borrows writable medium descriptors until return. All six
    // registers are in/out and the syscall may change memory.
    unsafe {
        core::arch::asm!("syscall",inout("rax")op=>status,inout("rdi")a,inout("rsi")b,inout("rdx")c,inout("r10")d,inout("r8")e,inout("r9")f,out("rcx")_,out("r11")_);
    }
    let out = [a, b, c, d, e, f];
    if status != 0 && out != [0; 6] {
        return Err(CallError::Other(u64::MAX));
    }
    if op == Op::IpcReplyRecv as u64 && status & quartz_abi::ipc::REPLIED != 0 {
        return Err(CallError::AfterReply(status ^ quartz_abi::ipc::REPLIED));
    }
    CallError::status(status)?;
    Ok(out)
}
pub fn log(handle: u64, bytes: &[u8]) -> Reply {
    call(
        Op::DebugLog as u64,
        [handle, bytes.as_ptr() as u64, bytes.len() as u64, 0, 0, 0],
    )
}
pub fn close(id: u64) -> Reply {
    call(Op::CapClose as u64, [id, 0, 0, 0, 0, 0])
}
pub fn revoke(id: u64) -> Reply {
    call(Op::CapRevoke as u64, [id, 0, 0, 0, 0, 0])
}
pub fn derive(id: u64, rights: R) -> Reply {
    call(Op::CapDerive as u64, [id, rights.bits(), 0, 0, 0, 0])
}
pub fn seal(factory: u64, source: u64) -> Reply {
    call(Op::VmoSeal as u64, [factory, source, 0, 0, 0, 0])
}
/// One page in the VM arena. The kernel rejects runtime mappings and
/// requires matching space and VMO grants for both operations.
#[cfg(feature = "lab")]
pub fn shared_page(space: u64, object: u64, base: u64, access: u64) -> Reply {
    let op = if access == 0 { Op::VmUnmap } else { Op::VmMap };
    call(op as u64, [space, object, base, 0, 4096, access])
}
#[cfg(feature = "lab")]
pub fn protect_page(space: u64, object: u64, base: u64, access: u64) -> Reply {
    call(Op::VmProtect as u64, [space, object, base, 0, 4096, access])
}
pub fn create(budget: u64, bytes: u64) -> Reply {
    call(Op::VmoCreate as u64, [budget, bytes, 0, 0, 0, 0])
}
/// Fail closed on any unexpected status before signalling completion.
#[cfg(feature = "lab")]
pub fn check(boot: &Bootstrap, scenario: u64) -> Result<(), CallError> {
    let [b, s, debug, ..] = boot.handles;
    fn expect(r: Reply, e: Error) -> Result<(), CallError> {
        if r == Err(e.into()) {
            Ok(())
        } else {
            Err(Error::Invalid.into())
        }
    }
    expect(
        call(Op::ProcCreate as u64, [b, s, 1, 1, 1, 1]),
        Error::Unsupported,
    )?;
    expect(call(u64::MAX, [0; 6]), Error::Unsupported)?;
    expect(call(Op::VmoClone as u64, [0; 6]), Error::Unsupported)?;
    expect(
        call(Op::ThreadExit as u64, [0, 0, 0, 0, 0, 1]),
        Error::Invalid,
    )?;
    expect(
        call(Op::CapClose as u64, [b, 1, 0, 0, 0, 0]),
        Error::Invalid,
    )?;
    expect(create(s, 4096), Error::Denied)?;
    expect(create(b, 1), Error::Invalid)?;
    expect(log(b, b"denied"), Error::Denied)?;
    let count = boot
        .count
        .checked_sub(match scenario {
            0 => 0,
            4 => 2,
            _ => 4,
        })
        .ok_or(Error::Invalid)?;
    if count == 3 {
        expect(
            call(Op::DebugLog as u64, [debug, u64::MAX, 2, 0, 0, 0]),
            Error::Invalid,
        )?;
        log(debug, b"init alive")?;
        expect(log(debug, b"again"), Error::Quota)?;
    } else if count != 2 || (scenario == 0 && debug != 0) {
        return Err(Error::Denied.into());
    }
    let obj = create(b, 4096)?;
    let weak = derive(obj, R::MAP | R::READ)?;
    let base = 0x300_0000;
    let map = |tag: Op, space, object, mode| call(tag as u64, [space, object, base, 0, 4096, mode]);
    expect(map(Op::VmMap, s, obj, 5), Error::Denied)?;
    expect(seal(b, obj), Error::Denied)?;
    expect(map(Op::VmMap, b, obj, 3), Error::Denied)?;
    expect(map(Op::VmMap, s, weak, 3), Error::Denied)?;
    map(Op::VmMap, s, weak, 1)?;
    revoke(obj)?;
    expect(close(weak), Error::Stale)?;
    map(Op::VmMap, s, obj, 3)?;
    map(Op::VmProtect, s, obj, 1)?;
    map(Op::VmUnmap, s, obj, 0)?;
    close(obj)?;
    Ok(())
}

pub fn service_process(manager: u64, budget: u64) -> Reply {
    use quartz_abi::launch::{MAJOR, NAMED};
    call(
        Op::ProcCreateEmpty as u64,
        [manager, budget, MAJOR, NAMED, 0, 0],
    )
}
pub fn load_service(process: u64, manifest: &[u64], grants: &[[u64; 3]]) -> Reply {
    call(
        Op::ProcLoad as u64,
        [
            process,
            manifest.as_ptr() as u64,
            core::mem::size_of_val(manifest) as u64,
            grants.as_ptr() as u64,
            grants.len() as u64,
            0,
        ],
    )
}
pub fn empty_process(manager: u64, budget: u64) -> Reply {
    call(
        Op::ProcCreateEmpty as u64,
        [
            manager,
            budget,
            quartz_abi::launch::MAJOR,
            quartz_abi::launch::TYPED,
            0,
            0,
        ],
    )
}
pub fn load_process(process: u64, manifest: &[u64]) -> Reply {
    call(
        Op::ProcLoad as u64,
        [
            process,
            manifest.as_ptr() as u64,
            core::mem::size_of_val(manifest) as u64,
            0,
            0,
            0,
        ],
    )
}

/// Wait for a possible change to a mapped shared u32. Always recheck it.
pub fn futex_wait(address: u64, expected: u32, deadline: u64) -> Reply {
    call(
        Op::FutexWait as u64,
        [address, u64::from(expected), deadline, 0, 0, 0],
    )
}
pub fn futex_wake(address: u64, count: u32) -> Reply {
    call(
        Op::FutexWake as u64,
        [address, u64::from(count), 0, 0, 0, 0],
    )
}
pub fn clock_read() -> Reply {
    call(Op::ClockRead as u64, [0; 6])
}
/// Success on the zero-argument clock operation negotiates the page.
pub struct Clock(core::cell::Cell<u64>);
impl Clock {
    pub fn open() -> Result<Self, CallError> {
        clock_read().map(|now| Self(core::cell::Cell::new(now)))
    }
    pub fn cached(&self) -> Reply {
        let now = quartz_abi::time::after(self.0.get(), |i| {
            // SAFETY: ClockRead negotiated a permanent, loader-owned read-only
            // page in this process. The sampler requests aligned words 0 and 1.
            // x86 orders these volatile loads. No Rust reference crosses a trap.
            unsafe {
                (quartz_abi::time::PAGE as *const u64)
                    .wrapping_add(i)
                    .read_volatile()
            }
        })
        .map_or_else(clock_read, Ok)?;
        self.0.set(now);
        Ok(now)
    }
}
pub fn event() -> Reply {
    call(Op::EventCreate as u64, [0; 6])
}
pub fn signal(event: u64, set: u64, clear: u64) -> Reply {
    call(Op::EventSignal as u64, [event, set, clear, 0, 0, 0])
}
pub fn event_wait(event: u64, mask: u64, deadline: u64) -> Reply {
    call(Op::EventWait as u64, [event, mask, deadline, 0, 0, 0])
}
pub fn wait_set() -> Reply {
    call(Op::WaitSetCreate as u64, [0; 6])
}
pub fn attach(set: u64, key: u64, event: u64, mask: u64) -> Reply {
    call(Op::WaitSetControl as u64, [set, 1, key, event, mask, 0])
}
pub fn rearm(set: u64, key: u64, generation: u64) -> Reply {
    call(Op::WaitSetControl as u64, [set, 2, key, 0, 0, generation])
}
pub fn remove(set: u64, key: u64, generation: u64) -> Reply {
    call(Op::WaitSetControl as u64, [set, 3, key, 0, 0, generation])
}
pub fn wait_many(set: u64, count: u64, deadline: u64) -> Result<[u64; 4], CallError> {
    words(Op::WaitMany as u64, [set, count, deadline, 0, 0, 0])
}

pub fn endpoint() -> Reply {
    call(Op::EndpointCreate as u64, [1, 0, 0, 0, 0, 0])
}
pub fn object_query(handle: u64) -> Result<[u64; 4], CallError> {
    words(Op::ObjectQuery as u64, [handle, 0, 0, 0, 0, 0])
}
#[derive(Clone, Copy)]
pub enum Action {
    Grant,
    Call,
    Receive,
    Reply,
    ReplyReceive,
}
impl Action {
    fn number(self) -> u64 {
        let op = match self {
            Self::Grant => Op::CapGrant,
            Self::Call => Op::IpcCall,
            Self::Receive => Op::IpcRecv,
            Self::Reply => Op::IpcReply,
            Self::ReplyReceive => Op::IpcReplyRecv,
        };
        op as u64
    }
    pub fn short(self, h: u64, ns: u64, [a, b, c, d]: [u64; 4]) -> Result<[u64; 6], CallError> {
        six(
            self.number(),
            [h, quartz_abi::ipc::deadline(ns, false)?, a, b, c, d],
        )
    }
    #[inline(never)]
    pub fn transfer(
        self,
        h: u64,
        ns: u64,
        input: &[u8],
        output: &mut [u8],
        offers: &[(u64, R)],
        accept: u8,
    ) -> Result<[u64; 6], CallError> {
        use quartz_abi::ipc;
        if input.len().max(output.len()) > ipc::MAX
            || offers.len() > 2
            || accept > 2
            || (matches!(self, Self::Reply) && (!output.is_empty() || accept != 0))
            || (matches!(self, Self::Receive) && (!offers.is_empty() || !input.is_empty()))
            || (matches!(self, Self::Grant) && offers.is_empty())
        {
            return Err(quartz_abi::Error::Invalid.into());
        }
        let mut storage = [0u8; 4096 + 48 + ipc::MAX];
        let skip = storage.as_ptr().align_offset(4096);
        let p = &mut storage[skip..][..48 + ipc::MAX];
        p[0] = 2;
        p[2] = 48;
        p[4..6].copy_from_slice(&(input.len() as u16).to_le_bytes());
        p[6..8].copy_from_slice(&(output.len() as u16).to_le_bytes());
        p[8] = offers.len() as u8;
        p[9] = accept;
        for (i, (handle, rights)) in offers.iter().enumerate() {
            let at = 16 + i * 16;
            p[at..at + 8].copy_from_slice(&handle.to_le_bytes());
            p[at + 8..at + 16].copy_from_slice(&rights.bits().to_le_bytes());
        }
        p[48..48 + input.len()].copy_from_slice(input);
        let out = six(
            self.number(),
            [h, ipc::deadline(ns, true)?, p.as_mut_ptr() as u64, 0, 0, 0],
        )?;
        output.copy_from_slice(&p[48..48 + output.len()]);
        Ok(out)
    }
    #[inline(never)]
    pub fn medium(
        self,
        h: u64,
        ns: u64,
        input: &[u8],
        output: &mut [u8],
    ) -> Result<[u64; 6], CallError> {
        use quartz_abi::ipc;
        if input.len().max(output.len()) > ipc::MAX
            || matches!(self, Self::Reply) && !output.is_empty()
        {
            return Err(quartz_abi::Error::Invalid.into());
        }
        let mut storage = [0u8; 4096 + 16 + ipc::MAX];
        let skip = storage.as_ptr().align_offset(4096);
        let p = &mut storage[skip..][..16 + ipc::MAX];
        p[0] = 1;
        p[2] = 16;
        p[4..6].copy_from_slice(&(input.len() as u16).to_le_bytes());
        p[6..8].copy_from_slice(&(output.len() as u16).to_le_bytes());
        p[16..16 + input.len()].copy_from_slice(input);
        let result = six(
            self.number(),
            [h, ipc::deadline(ns, true)?, p.as_mut_ptr() as u64, 0, 0, 0],
        )?;
        output.copy_from_slice(&p[16..16 + output.len()]);
        Ok(result)
    }
}
