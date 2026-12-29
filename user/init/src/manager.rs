//! The unprivileged manager selects only the boot-approved archive layout.
use orion_elf::package;
use orion_rt::calls;
use quartz_abi::{Error, Rights};
pub(super) fn run(
    thread: &mut orion_rt::Thread<'_>,
    scenario: u64,
) -> Result<(), orion_rt::CallError> {
    let archive = thread.archive();
    let authority = thread.boot.handles[thread.boot.count as usize - 1];
    let budget = thread.boot.handles[0];
    let rejected = scenario == 6;
    let extended = scenario == 5;
    let scenario = if rejected {
        3
    } else if extended {
        super::workers::progress();
        3
    } else {
        scenario
    };
    if scenario == 4 {
        return synthetic(
            authority,
            budget,
            thread.boot.handles[thread.boot.count as usize - 2],
        );
    }
    let binary = quartz_boot::archive::Archive::parse(archive)
        .map_err(|_| Error::Invalid)?
        .get("child")
        .ok_or(Error::Invalid)?;
    let image = package::decode(binary)?;
    let start = (thread.boot.count as usize)
        .checked_sub(4)
        .ok_or(Error::Invalid)?;
    let handles = thread.boot.handles[start..start + 3]
        .try_into()
        .map_err(|_| Error::Invalid)?;
    let words = image.manifest(handles);
    let proc = || calls::empty_process(authority, budget);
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
        _ => return Err(Error::Invalid.into()),
    };
    for (index, &(mode, supervision)) in cases[..count].iter().enumerate() {
        let p = proc()?;
        if index == 0 {
            for (i, bad) in [
                (3, image.entry + 1),
                (5, Rights::MANAGE.bits()),
                (6, words[11]),
                (9, 0),
                (20, 3),
            ] {
                let mut altered = words;
                altered[i] = bad;
                if calls::load_process(p, &altered) != Err(Error::Denied.into()) {
                    return Err(Error::Denied.into());
                }
            }
        }
        calls::load_process(p, &words)?;
        let t = calls::thread(
            p,
            image.entry,
            if extended && index <= 1 {
                10 + mode
            } else {
                mode
            },
            supervision,
        )?;
        if calls::wait(p) != Err(Error::Busy.into()) {
            return Err(Error::Invalid.into());
        }
        if mode == 1 {
            if extended {
                calls::start(t)?;
                // The child spins without issuing another syscall.
                super::workers::progress();
                // Yields alone can finish inside the child's exhausted
                // quota window. Give it two complete refill periods with
                // the parent parked. The lab still requires a real IRQ.
                let event = calls::event()?;
                let until = calls::clock_read()?.saturating_add(60_000_000);
                if calls::event_wait(event, 1, until) != Err(Error::Timeout.into()) {
                    return Err(Error::Invalid.into());
                }
                calls::close(event)?;
                if calls::wait(p) != Err(Error::Busy.into()) {
                    return Err(Error::Invalid.into());
                }
            }
            if rejected {
                calls::start(t)?;
                if terminal(p)? != [STOPPED, 0, 0, 0] {
                    return Err(Error::Invalid.into());
                }
            } else {
                calls::stop(p)?;
            }
            if calls::stop(t) != Err(Error::Stale.into()) {
                return Err(Error::Invalid.into());
            }
        } else {
            calls::start(t)?;
        }
        if calls::start(t) != Err(Error::Busy.into()) {
            return Err(Error::Denied.into());
        }
        let [reason, addr, err, reply] = terminal(p)?;
        let expected = match mode {
            0 => [42, 0, 0],
            1 => [STOPPED, 0, 0],
            2 | 3 => [FAULT + 14, 0x5ffe_ffff, 4],
            4 => [FAULT + 14, 0xffff_ffff_8000_0000, 5],
            5 | 8 | 9 => [FAULT + 13, 0, 0],
            6 | 7 => [FAULT + 7, 0, 0],
            _ => return Err(Error::Invalid.into()),
        };
        if [reason, addr, err] != expected {
            return Err(Error::Invalid.into());
        }
        if supervision == SUPERVISE {
            if reply == 0 {
                return Err(Error::Invalid.into());
            }
            if let Some(old) = stale {
                // The previous handle must stay stale even when its slot holds a live reply.
                if reply == old
                    || calls::terminate(old) != Err(Error::Stale.into())
                    || calls::wait(p)?[3] != reply
                {
                    return Err(Error::Invalid.into());
                }
            }
            if mode == 3 {
                calls::close(reply)?;
            } else {
                calls::terminate(reply)?;
            }
            if calls::terminate(reply) != Err(Error::Stale.into()) {
                return Err(Error::Invalid.into());
            }
            stale = Some(reply);
        } else if reply != 0 {
            return Err(Error::Invalid.into());
        }
        if calls::wait(t)? != [reason, addr, err, 0] {
            return Err(Error::Invalid.into());
        }
        if scenario == 3 {
            thread.heartbeat([index as u64 + 1, reason, addr, err]);
        }
        if mode == 1 {
            calls::close(p)?;
            if proc() != Err(Error::Busy.into())
                || calls::wait(t)? != [STOPPED, 0, 0, 0]
                || calls::wait(p) != Err(Error::Stale.into())
            {
                return Err(Error::Invalid.into());
            }
            calls::close(t)?;
        } else {
            calls::close(t)?;
            calls::close(p)?;
        }
    }
    Ok(())
}

fn terminal(p: u64) -> Result<[u64; 4], orion_rt::CallError> {
    loop {
        match calls::wait(p) {
            Err(orion_rt::CallError::Known(Error::Busy)) => {
                calls::yield_now()?;
            }
            result => return result,
        }
    }
}

fn synthetic(authority: u64, budget: u64, code: u64) -> Result<(), orion_rt::CallError> {
    use quartz_abi::launch::{MAJOR, SELF_WAIT, TYPED};
    let p = calls::empty_process(authority, budget)?;
    const PC: u64 = 0x400000;
    let mut row = [
        MAJOR, 88, TYPED, PC, 0x60000000, SELF_WAIT, code, PC, 0, 4096, 5,
    ];
    for (i, bad, error) in [
        (5, Rights::MANAGE.bits(), Error::Denied),
        (4, 1, Error::Invalid),
        (6, budget, Error::Denied),
        (2, 3, Error::Unsupported),
    ] {
        let old = core::mem::replace(&mut row[i], bad);
        if calls::load_process(p, &row) != Err(error.into()) {
            return Err(Error::Invalid.into());
        }
        row[i] = old;
    }
    let mut overlap = [0; 16];
    overlap[..11].copy_from_slice(&row);
    overlap[1] = 128;
    overlap[11..].copy_from_slice(&row[6..]);
    if calls::load_process(p, &overlap) != Err(Error::Busy.into()) {
        return Err(Error::Invalid.into());
    }
    calls::load_process(p, &row)?;
    for (sp, tls) in [
        (0x60000001, 0x801000),
        (0x60000000, 0x800000),
        (0x801000, 0x801000),
    ] {
        if calls::thread_with_context(p, PC, 0, false, sp, tls) != Err(Error::Invalid.into()) {
            return Err(Error::Denied.into());
        }
    }
    let t = calls::thread_with_context(p, PC, 0, false, 0x60000000, 0x801000)?;
    calls::start(t)?;
    if calls::start(t) != Err(Error::Busy.into()) || terminal(p)? != [42, 0, 0, 0] {
        return Err(Error::Invalid.into());
    }
    calls::close(t)?;
    calls::close(p)?;
    calls::close(code)?;
    Ok(())
}
