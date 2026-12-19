//! Unprivileged static loader. The kernel sees bounded mapping requests,
//! never an ELF header for a child.
use orion_rt::calls;
use quartz_abi::{Error, Rights};
use quartz_core::{
    elf::{Machine, plan},
    hal::Access,
};
pub(super) fn run(thread: &mut orion_rt::Thread, scenario: u64) -> Result<(), Error> {
    let archive = thread.archive();
    let authority = thread.boot.handles[thread.boot.count as usize - 1];
    let budget = thread.boot.handles[0];
    let binary = quartz_boot::archive::Archive::parse(archive)
        .map_err(|_| Error::Invalid)?
        .get("child")
        .ok_or(Error::Invalid)?;
    let plan = plan(binary, Machine::X86_64)?;
    let mut segments = [[0u64; 5]; 8];
    for (dst, s) in segments.iter_mut().zip(plan.segments()) {
        let offset = (s.data.as_ptr() as usize)
            .checked_sub(archive.as_ptr() as usize)
            .ok_or(Error::Invalid)?;
        *dst = [
            s.address,
            s.bytes,
            offset as u64,
            s.data.len() as u64,
            match s.access {
                Access::Read => 1,
                Access::ReadWrite => 3,
                Access::ReadExecute => 5,
            },
        ];
    }
    let proc = |grant| {
        calls::process(
            authority,
            budget,
            &segments[..plan.segments().len()],
            plan.entry,
            grant,
        )
    };
    if proc(Rights::MANAGE.bits()) != Err(Error::Denied) {
        return Err(Error::Denied);
    }

    use quartz_abi::task::{FAULT, STOPPED, SUPERVISE};
    let mut stale = None;
    let cases = &[
        (0, 0),
        (1, 0),
        (2, SUPERVISE),
        (2, SUPERVISE),
        (2, 0),
        (3, SUPERVISE),
        (4, 0),
        (5, 0),
        (6, 0),
        (7, 0),
        (8, 0),
        (9, 0),
        (0, 0),
    ];
    let count = match scenario {
        1 => 1,
        2 => 6,
        3 => cases.len(),
        _ => return Err(Error::Invalid),
    };
    for (index, &(mode, supervision)) in cases[..count].iter().enumerate() {
        let p = proc(Rights::WAIT.bits())?;
        let t = calls::thread(p, plan.entry, mode, supervision)?;
        if calls::wait(p) != Err(Error::Busy) {
            return Err(Error::Invalid);
        }
        if mode == 1 {
            calls::stop(p)?;
            if calls::stop(t) != Err(Error::Stale) {
                return Err(Error::Invalid);
            }
        } else {
            calls::start(t)?;
        }
        if calls::start(t) != Err(Error::Busy) {
            return Err(Error::Denied);
        }
        let [reason, addr, err, reply] = calls::wait(p)?;
        let expected = match mode {
            0 => [42, 0, 0],
            1 => [STOPPED, 0, 0],
            2 | 3 => [FAULT + 14, 0x5ffe_ffff, 4],
            4 => [FAULT + 14, 0xffff_ffff_8000_0000, 5],
            5 | 8 | 9 => [FAULT + 13, 0, 0],
            6 | 7 => [FAULT + 7, 0, 0],
            _ => return Err(Error::Invalid),
        };
        if [reason, addr, err] != expected {
            return Err(Error::Invalid);
        }
        if supervision == SUPERVISE {
            if reply == 0 {
                return Err(Error::Invalid);
            }
            if let Some(old) = stale {
                // The previous handle must stay stale even when its slot holds a live reply.
                if reply == old
                    || calls::terminate(old) != Err(Error::Stale)
                    || calls::wait(p)?[3] != reply
                {
                    return Err(Error::Invalid);
                }
            }
            if mode == 3 {
                calls::close(reply)?;
            } else {
                calls::terminate(reply)?;
            }
            if calls::terminate(reply) != Err(Error::Stale) {
                return Err(Error::Invalid);
            }
            stale = Some(reply);
        } else if reply != 0 {
            return Err(Error::Invalid);
        }
        if calls::wait(t)? != [reason, addr, err, 0] {
            return Err(Error::Invalid);
        }
        if scenario == 3 {
            thread.heartbeat([index as u64 + 1, reason, addr, err]);
        }
        if mode == 1 {
            calls::close(p)?;
            if proc(Rights::WAIT.bits()) != Err(Error::Busy)
                || calls::wait(t)? != [STOPPED, 0, 0, 0]
                || calls::wait(p) != Err(Error::Stale)
            {
                return Err(Error::Invalid);
            }
            calls::close(t)?;
        } else {
            calls::close(t)?;
            calls::close(p)?;
        }
    }
    Ok(())
}
