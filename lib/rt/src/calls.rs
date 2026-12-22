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
pub fn process(parent: u64, budget: u64, segments: &[[u64; 5]], entry: u64, grant: u64) -> Reply {
    call(
        Op::ProcCreate as u64,
        [
            parent,
            budget,
            segments.as_ptr() as u64,
            segments.len() as u64,
            entry,
            grant,
        ],
    )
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
fn words(op: u64, [mut a, mut b, mut c, mut d, e, f]: [u64; 6]) -> Result<[u64; 4], CallError> {
    let status: u64;
    // SAFETY: Internal veneers restrict VM operations to the reserved mapping
    // arena, away from the program, heap, TLS and stack. Registers match ABI v0.
    unsafe {
        core::arch::asm!("syscall",inout("rax")op=>status,inout("rdi")a,inout("rsi")b,inout("rdx")c,inout("r10")d,inout("r8")e=>_,inout("r9")f=>_,out("rcx")_,out("r11")_);
    }
    CallError::status(status)?;
    Ok([a, b, c, d])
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
        .checked_sub(u64::from(scenario != 0) + u64::from(scenario == 4))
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
