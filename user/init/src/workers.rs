//! Two siblings exchange counters through the same BSS without syscalls.
use core::sync::atomic::{AtomicU64, Ordering};
use orion_rt::{Thread, calls::*};
use quartz_abi::{Error, task::ThreadLayout};
static MAIN: AtomicU64 = AtomicU64::new(0);
static WORKER: AtomicU64 = AtomicU64::new(0);
const PC: u64 = 0x400000;
pub(super) fn progress() {
    for _ in 0..256 {
        if yield_now() != Ok(0) {
            exit(17)
        }
    }
}
fn pair(thread: &mut Thread<'_>, tag: u64) {
    let (me, peer) = if matches!(tag, 0x60 | 0x64) {
        (&MAIN, &WORKER)
    } else {
        (&WORKER, &MAIN)
    };
    thread.tls[16..24].copy_from_slice(&tag.to_le_bytes());
    for round in 1..=12 {
        me.store(round, Ordering::Release);
        orion_rt::preemption_probe(peer, round, tag);
    }
}
pub(super) fn run(mut thread: Thread<'_>, tag: u64) -> ! {
    let layout = ThreadLayout::worker(1).unwrap_or_else(|_| exit(1));
    if thread.boot.count != 1 || thread.tls[16..24] != [0; 8] {
        exit(2)
    }
    if matches!(tag, 0x61 | 0x65) {
        if tag == 0x65 {
            progress();
        }
        pair(&mut thread, tag);
        exit(41)
    }
    if tag == 0x62 {
        exit(42)
    }
    if tag == 0x63 {
        orion_rt::worker_guard_probe(layout)
    }
    let manager = thread.boot.handles[0];
    let create = |arg| thread_with_context(manager, PC, arg, false, layout.stack(), layout.tls());
    if thread_with_context(manager, PC, 0, false, layout.stack(), layout.tls() + 4096)
        != Err(Error::Invalid.into())
    {
        exit(3)
    }
    let pending = create(0x61).unwrap_or_else(|_| exit(4));
    if create(0x61) != Err(Error::Busy.into())
        || close(pending) != Ok(0)
        || start(pending) != Err(Error::Stale.into())
    {
        exit(5)
    }
    let first = create(if tag == 0x64 { 0x65 } else { 0x61 }).unwrap_or_else(|_| exit(6));
    if start(first) != Ok(0) || start(first) != Err(Error::Busy.into()) {
        exit(7)
    }
    if tag == 0x64 {
        progress();
    }
    pair(&mut thread, tag);
    let second = loop {
        match create(0x62) {
            Ok(next) => break next,
            Err(orion_rt::CallError::Known(Error::Busy)) => {
                if yield_now() != Ok(0) {
                    exit(8)
                }
            }
            _ => exit(9),
        }
    };
    if start(first) != Err(Error::Stale.into()) || close(first) != Ok(0) || start(second) != Ok(0) {
        exit(10)
    }
    while start(second) == Err(Error::Busy.into()) {
        if yield_now() != Ok(0) {
            exit(11)
        }
    }
    if start(second) != Err(Error::Stale.into()) || close(second) != Ok(0) {
        exit(12)
    }
    let doomed = create(0x63).unwrap_or_else(|_| exit(13));
    if start(doomed) != Ok(0) {
        exit(14)
    }
    // A guard fault must terminate this sibling too. Any resumption
    // after the worker disappears is a failure.
    while start(doomed) == Err(Error::Busy.into()) {
        if yield_now() != Ok(0) {
            exit(15)
        }
    }
    exit(16)
}
